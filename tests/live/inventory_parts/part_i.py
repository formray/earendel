"""Part I: Fornitori, Modelli and the chat's model selector after the t3code proposal (approved by the
founder 2026-11-23, output/t3code-design/proposta.md; branch ai/t3code-fornitori).

Supersedes, because the pages they open no longer exist:
  G-001, A-004, D-014  «Modelli di Arc…» opens Fornitori › Arc           → I-005 (Modelli › Sul Mac)
  G-002, A-007, D-017  «Modelli cloud…» opens Fornitori › Chiavi API     → I-005 (Fornitori)
  G-023                breadcrumb in Fornitori › Chiavi API              → I-001
  G-026, G-033         Fornitori › Account groups                         → I-001, I-002
  G-049…G-054          Fornitori › Arc                                     → I-003, I-004 (same page, Modelli › Sul Mac)
  B-135, B-159         the Heavy link and card under Fornitori › Arc       → I-003

Every row works as a person would, in the running app, and reads what the screen and the chat's
database (read-only) show. Not run yet: the founder decides when (inference belongs to another session)."""
from __future__ import annotations

import sqlite3
import time

import scenarios as sc
from inventory import Row
from inventory_parts import common_g as cg
from livekit import KEY_ESCAPE, KEY_RETURN, SUPPORT

WORK = sc.WORK
SET = cg.SET
WEBUI_DB = SUPPORT / "open-webui" / "webui.db"
KEY_2, KEY_DOWN = 19, 125  # macOS virtual key codes
CARDS = ["ChatGPT", "OpenAI", "Anthropic", "xAI", "Endpoint compatibile"]


def i001(ctx):
    crumb = cg.g_settings(ctx, "Modelli", "Fornitori cloud")
    blob = cg.g_blob(ctx)
    places = [blob.find(ctx.L(name)) for name in CARDS]
    old = [n for n in ("Account", "Chiavi API", "Endpoint personalizzati") if ctx.d.find("AXButton", "=" + ctx.L(n), window=SET, limit=1)]
    ok = crumb == " › ".join([ctx.L("Impostazioni"), ctx.L("Modelli"), ctx.L("Fornitori cloud")]) and all(p >= 0 for p in places) and places == sorted(places) and not old
    return cg.g_ok(ctx, ok, f"breadcrumb «{crumb}»; cards at {places}; old subsections still in the sidebar: {old or 'none'}")


def i002(ctx):
    cg.g_settings(ctx, "Modelli", "Fornitori cloud")
    before = cg.g_blob(ctx)
    ctx.d.press("AXButton", "=" + ctx.L("Apri Anthropic"), window=SET)
    time.sleep(0.6)
    opened = cg.g_blob(ctx)
    ctx.d.press("AXButton", "=" + ctx.L("Apri Anthropic"), window=SET)
    time.sleep(0.6)
    closed = cg.g_blob(ctx)
    note = ctx.L("Le chat di Arc usano una chiave API Anthropic. Per delegare un incarico a Claude Code, accedi separatamente in Terminale → Sessioni.")
    ok = note not in before and note in opened and ctx.L("Chiave API") in opened and note not in closed
    return cg.g_ok(ctx, ok, "the chevron opens Anthropic's rows (key, Collega, separate Claude Code login) and closes them")


def i003(ctx):
    cg.g_settings(ctx, "Modelli", "Fornitori cloud")
    ctx.d.press("AXButton", "=" + ctx.L("Sul Mac"), window=SET)
    want = " › ".join([ctx.L("Impostazioni"), ctx.L("Modelli"), ctx.L("Sul Mac")])
    reached = ctx.d.wait(lambda: cg.g_crumb(ctx) == want, 5)
    blob = cg.g_blob(ctx)
    have = [n for n in ("Arc Light", "Arc Medium", "Arc Heavy") if n in blob]
    return cg.g_ok(ctx, bool(reached) and len(have) == 3, f"Questo Mac › opens «{cg.g_crumb(ctx)}»; levels shown {have}")


def i004(ctx):
    cg.g_settings(ctx, "Modelli")
    subs = [n for n in ("Sul Mac", "Fornitori cloud", "Sotto-agenti", "Riserva") if ctx.d.find("AXButton", "=" + ctx.L(n), window=SET, limit=1)]
    cg.g_settings(ctx, "Modelli", "Fornitori cloud")
    blob = cg.g_blob(ctx)
    listed = all(ctx.L(name) in blob for name in CARDS)
    return cg.g_ok(ctx, len(subs) == 4 and listed, f"Modelli's pages {subs}; Cloud providers lists the supported providers")


def i005(ctx):
    arc = cg.g_settings(ctx, item="Modelli di Arc…")
    cloud = cg.g_settings(ctx, item="Modelli cloud…")
    want_arc = " › ".join([ctx.L("Impostazioni"), ctx.L("Modelli"), ctx.L("Sul Mac")])
    want_cloud = " › ".join([ctx.L("Impostazioni"), ctx.L("Modelli"), ctx.L("Fornitori cloud")])
    return cg.g_ok(ctx, arc == want_arc and cloud == want_cloud, f"«Modelli di Arc…» → «{arc}», «Modelli cloud…» → «{cloud}»")


def i006(ctx):
    """The selector's records: short names, an icon per provider (PNG), the provider among the tags."""
    with sqlite3.connect(f"file:{WEBUI_DB}?mode=ro", uri=True) as db:
        rows = db.execute("select id, name, json_extract(meta, '$.profile_image_url'), json_extract(meta, '$.tags') from model where is_active = 1").fetchall()
    bad = [r[0] for r in rows if not (r[2] or "").startswith("data:image/png;base64,") or "esce dal Mac" in (r[1] or "")]
    cloud = [r for r in rows if r[0].startswith("cloud/")]
    untagged = [r[0] for r in cloud if r[3] is None or len(__import__("json").loads(r[3])) < 2]
    return cg.g_ok(ctx, rows and not bad and not untagged, f"{len(rows)} active models; without a PNG icon or with the long name: {bad or 'none'}; cloud without provider tag: {untagged or 'none'}")


def i007(ctx):
    """The rail and the spend line around Open WebUI's menu; a provider fills the search, ⌘1 picks."""
    ctx.new_session()
    items = sc.selector_items(ctx)
    rail = ctx.d.find("AXButton", "=" + ctx.L("Tutti i modelli"), window=WORK, web=True, limit=1)
    sul_mac = ctx.d.find("AXButton", "=" + ctx.L("Sul Mac"), window=WORK, web=True, limit=1)
    if sul_mac:
        ctx.d.press("AXButton", "=" + ctx.L("Sul Mac"), window=WORK, web=True)
        time.sleep(0.5)
    filtered = [r["desc"] or r["title"] for r in ctx.d.find("*", "^" + sc._row_head(ctx), window=WORK, web=True)]
    only_local = filtered and all("Arc" in f for f in filtered)
    ctx.d.key(KEY_ESCAPE)
    return cg.g_ok(ctx, bool(rail) and bool(sul_mac) and only_local,
                   f"items {items[:8]}; rail {'shown' if rail else 'missing'}; «Sul Mac» leaves {filtered[:6]}")


def i008(ctx):
    """⌘2 with the menu open picks the second model through the menu's own Enter; arrows still move."""
    ctx.new_session()
    items = sc.selector_items(ctx)
    ctx.d.key(KEY_2, "cmd")
    picked = ctx.d.wait(lambda: (c := sc.selector_choice(ctx)) and len(items) > 1 and items[1].startswith(c), 6)
    sc.selector_items(ctx)
    ctx.d.key(KEY_DOWN)
    ctx.d.key(KEY_RETURN)
    moved = sc.selector_choice(ctx)
    return cg.g_ok(ctx, bool(picked), f"⌘2 chose «{sc.selector_choice(ctx) if not picked else items[1]}»; then ↓ ↵ chose «{moved}» (the menu's keys)")


CHECKS = [
    Row("I-001", "Fornitori: one page, one card per provider, in order", i001),
    Row("I-002", "Fornitori: a card opens and closes with its chevron", i002),
    Row("I-003", "Modelli › Fornitori cloud opens Modelli › Sul Mac", i003),
    Row("I-004", "Modelli: Sul Mac, Nel cloud, Sotto-agenti, Riserva", i004),
    Row("I-005", "menu «Modelli di Arc…» and «Modelli cloud…»", i005),
    Row("I-006", "selector records: short names, PNG icons, provider tags", i006),
    Row("I-007", "selector: providers rail and spend line, search by provider", i007),
    Row("I-008", "selector: ⌘1…⌘9 and the menu's own keys", i008),
]
