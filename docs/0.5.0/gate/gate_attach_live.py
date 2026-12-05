#!/usr/bin/env python3
"""The gate's basic chat cases with pictures and documents (docs/0.5.0/gate/attachments/CASES.md),
sent through a running Earendel.app by the live kit (tests/live), as a person would: a new chat,
the file attached from the «+» panel, the question typed. Run on the previous build first, then on
the candidate, with the same command.

    python3 docs/0.5.0/gate/gate_attach_live.py --launch <Earendel.app> --relaunch

A1-A8 are automated. A9 (paste) and A10 (drag) need real input on the screen: they are tried by
hand and written in the gate notes. Output: output/gate-attach/<run id>/turns.jsonl (ignored by git).
"""
from __future__ import annotations

import json
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[3]
FILES = Path(__file__).resolve().parent / "attachments"
sys.path.insert(0, str(ROOT / "tests" / "live"))

import scenarios as sc  # noqa: E402
import suite  # noqa: E402

TIMEOUT_S = 600


def low(text: str) -> str:
    return (text or "").lower()


def has_any(text: str, *words: str) -> bool:
    return any(w in low(text) for w in words)


def order(text: str, *groups: tuple[str, ...]) -> bool:
    """Each group's first mention comes after the previous group's."""
    places = []
    for group in groups:
        found = [low(text).find(w) for w in group if low(text).find(w) >= 0]
        if not found:
            return False
        places.append(min(found))
    return places == sorted(places)


def number(text: str, value: str) -> bool:
    """`71.70` also as `71,70`; a whole number not inside a longer one."""
    variants = {value, value.replace(".", ",")}
    return any(re.search(rf"(?<![\d.,]){re.escape(v)}(?![\d])", text or "") for v in variants)


def out_dir(ctx: sc.Ctx) -> Path:
    path = ROOT / "output" / "gate-attach" / ctx.run_id
    path.mkdir(parents=True, exist_ok=True)
    return path


def record(ctx: sc.Ctx, case: str, how: str, turn: sc.Turn, checks: dict[str, bool]) -> None:
    for name, ok in checks.items():
        ctx.check(f"{case}: {name}", ok, f"«{(turn.answer or '')[:300]}»")
    ctx.check(f"{case}: turn succeeded", turn.outcome == "succeeded", turn.summary())
    row = {"case": case, "attached": how, "question": turn.question, "outcome": turn.outcome,
           "first_s": None if turn.first_ms is None else round(turn.first_ms / 1000, 1),
           "total_s": None if turn.total_ms is None else round(turn.total_ms / 1000, 1),
           "checks": checks, "answer": (turn.answer or "")[:4000]}
    if not ctx.d.dry:
        with (out_dir(ctx) / "turns.jsonl").open("a") as f:
            f.write(json.dumps(row, ensure_ascii=False) + "\n")


def one(ctx: sc.Ctx, case: str, files: list[str], question: str, checks) -> sc.Turn:
    ctx.new_session()
    how = "; ".join(ctx.attach(FILES / name) for name in files)
    turn = ctx.send(question, timeout=TIMEOUT_S)
    record(ctx, case, how, turn, checks(turn.answer))
    return turn


@sc.scenario("att-a1", "A1 picture: shapes, colours, order", quick=False)
def a1(ctx: sc.Ctx) -> None:
    turn = one(ctx, "A1", ["shapes.png"], "Describe this picture: which shapes, which colours, in what order from left to right?",
               lambda a: {"red circle, blue square, green triangle": has_any(a, "circle", "cerchio") and has_any(a, "square", "quadrato")
                          and has_any(a, "triangle", "triangolo"),
                          "left to right order": order(a, ("red", "rosso"), ("blue", "blu"), ("green", "verde"))})
    ctx.finish_session(turn.question, "A1")


@sc.scenario("att-a2", "A2-A3 picture with text: a receipt, then a follow-up", quick=False)
def a2(ctx: sc.Ctx) -> None:
    turn = one(ctx, "A2", ["receipt.png"], "What is the order total, and how many desk lamps were bought?",
               lambda a: {"total 71.70": number(a, "71.70"), "3 lamps": number(a, "3") or has_any(a, "three", "tre ")})
    follow = ctx.send("And how much did the bulbs cost altogether?", timeout=TIMEOUT_S)
    record(ctx, "A3", "(same chat)", follow, {"bulbs 12.00": number(follow.answer, "12.00") or number(follow.answer, "12")})
    ctx.finish_session(turn.question, "A2")


@sc.scenario("att-a4", "A4 PDF: a fact on page 3 of 3", quick=False)
def a4(ctx: sc.Ctx) -> None:
    turn = one(ctx, "A4", ["maintenance-log.pdf"], "Who replaced the relief valve, on which pump, and when?",
               lambda a: {"Ines Moreau": has_any(a, "moreau"), "pump 3": number(a, "3"),
                          "14 August 2026": number(a, "14") and has_any(a, "august", "agosto", "08", "/8")})
    ctx.finish_session(turn.question, "A4")


@sc.scenario("att-a5", "A5 Word document in Italian", quick=False)
def a5(ctx: sc.Ctx) -> None:
    turn = one(ctx, "A5", ["kestrel-notes.docx"], "Riassumi le decisioni della riunione.",
               lambda a: {"launch 29 January 2027": number(a, "29") and has_any(a, "gennaio", "january"),
                          "Carla owns the migration script": has_any(a, "carla"),
                          "beta closed to 40 testers": number(a, "40")})
    ctx.finish_session(turn.question, "A5")


@sc.scenario("att-a6", "A6 CSV: a total for one region", quick=False)
def a6(ctx: sc.Ctx) -> None:
    turn = one(ctx, "A6", ["sales.csv"], "What is the total of units for the East region?",
               lambda a: {"163": number(a, "163")})
    ctx.finish_session(turn.question, "A6")


@sc.scenario("att-a7", "A7 long text larger than the context share", quick=False)
def a7(ctx: sc.Ctx) -> None:
    turn = one(ctx, "A7", ["archive.txt"], "What was the cargo of the schooner Marisol, and where was it delivered?",
               lambda a: {"212 barrels of olive oil": number(a, "212") and has_any(a, "olive", "oliv"),
                          "Porto Vecchio": has_any(a, "porto vecchio")})
    ctx.finish_session(turn.question, "A7")


@sc.scenario("att-a8", "A8 two files in one message", quick=False)
def a8(ctx: sc.Ctx) -> None:
    turn = one(ctx, "A8", ["receipt.png", "sales.csv"],
               "Two questions: the receipt's order number, and the month with the most units in the North region.",
               lambda a: {"order 4471": number(a, "4471"), "April": has_any(a, "april", "aprile")})
    ctx.finish_session(turn.question, "A8")


CASES = "att-a1,att-a2,att-a4,att-a5,att-a6,att-a7,att-a8"

if __name__ == "__main__":
    extra = sys.argv[1:]
    sys.argv = [str(ROOT / "tests" / "live" / "suite.py"), "--only", f"start,{CASES}", *extra]
    sys.exit(suite.main())
