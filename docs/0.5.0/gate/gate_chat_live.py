#!/usr/bin/env python3
"""The 0.5.0 gate's five unseen chat requests, sent through the running integrated Earendel.app by the
live kit (tests/live), the same way as docs/0.5.0/s3-ab/chat_live.py. Written by the coordinator before
the gate; the requests were never shown to any session or used to tune anything.

    python3 docs/0.5.0/gate/gate_chat_live.py --launch <Earendel.app> --relaunch
    python3 docs/0.5.0/gate/gate_chat_live.py --dry-run

Requests 1 and 4 share a chat (4 edits 1's project). Output: output/gate-chat/<run id>/ (ignored by git).
"""
from __future__ import annotations

import json
import shutil
import sys
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parents[3]
sys.path.insert(0, str(ROOT / "tests" / "live"))
sys.path.insert(0, str(ROOT / "docs" / "0.5.0" / "s3-ab"))

import scenarios as sc  # noqa: E402
import suite  # noqa: E402
import chat_live as s3  # noqa: E402  (projects_now, longest_silence_s, timeouts)

REQUESTS = {
    1: "Make me a small command-line tool in Python that takes a folder and prints the ten largest files in it, "
       "biggest first, with human-readable sizes. Put it in a new project.",
    2: "Write a C program that reads lines from stdin and prints them in reverse order, using no more memory than "
       "the input needs. Build it and show me it works on a file with Windows line endings.",
    3: "What's the difference between a mutex and a semaphore? Keep it short, with one example where you'd choose each.",
    4: "Nel progetto della prima richiesta aggiungi un'opzione --min-size che esclude i file più piccoli di quella "
       "dimensione, e un test.",
    5: "Look up the current stable version of Rust and tell me what the headline change in it was.",
}
EXPECTED_ROUTE = {1: "develop", 2: "develop", 3: "chat", 4: "develop", 5: "chat"}


def out_dir(ctx: sc.Ctx) -> Path:
    path = ROOT / "output" / "gate-chat" / ctx.run_id
    path.mkdir(parents=True, exist_ok=True)
    return path


def ask(ctx: sc.Ctx, number: int) -> sc.Turn:
    before = s3.projects_now()
    started = time.time()
    timeout = s3.CHAT_TIMEOUT_S if EXPECTED_ROUTE[number] == "chat" else s3.JOB_TIMEOUT_S
    turn = ctx.send(REQUESTS[number], timeout=timeout)
    silence = s3.longest_silence_s(ctx, turn.request_id)
    after = s3.projects_now()
    touched = sorted((p for p, m in after.items() if p not in before or m > before[p] or m >= started), key=lambda p: -after[p])
    copy = None
    if touched and not ctx.d.dry:
        copy = out_dir(ctx) / f"request-{number}-project"
        if copy.exists():
            copy = out_dir(ctx) / f"request-{number}-project-{int(time.time())}"
        shutil.copytree(touched[0], copy, ignore=shutil.ignore_patterns("target", "node_modules", ".venv", "__pycache__"))
    row = {"request": number, "text": turn.question, "request_id": turn.request_id, "route": turn.route,
           "route_source": turn.route_source, "route_ms": turn.route_ms, "expected_route": EXPECTED_ROUTE[number],
           "outcome": turn.outcome, "total_s": None if turn.total_ms is None else round(turn.total_ms / 1000, 1),
           "longest_silence_s": None if silence is None else round(silence, 1),
           "projects_touched": touched, "project_copy": str(copy) if copy else None, "answer": turn.answer[:4000]}
    if not ctx.d.dry:
        with (out_dir(ctx) / "turns.jsonl").open("a") as f:
            f.write(json.dumps(row, ensure_ascii=False) + "\n")
    ctx.check(f"request {number}: route {EXPECTED_ROUTE[number]}", turn.route == EXPECTED_ROUTE[number], turn.summary())
    ctx.check(f"request {number}: turn succeeded", turn.outcome == "succeeded", turn.outcome or "no terminal event")
    if EXPECTED_ROUTE[number] == "develop":
        ctx.check(f"request {number}: no silence over {s3.SILENCE_LIMIT_S} s while it ran",
                  silence is not None and silence <= s3.SILENCE_LIMIT_S, f"longest {silence}")
        ctx.check(f"request {number}: a project was written", bool(touched) or ctx.d.dry, "; ".join(touched[:3]))
    return turn


@sc.scenario("gate-sizes", "Gate requests 1 and 4: a Python tool, then an Italian follow-up editing it", quick=False)
def gate_sizes(ctx: sc.Ctx) -> None:
    ctx.new_session()
    first = ask(ctx, 1)
    ask(ctx, 4)
    ctx.finish_session(first.question, "gate-sizes")


@sc.scenario("gate-reverse", "Gate request 2: a C program built and run on CRLF input", quick=False)
def gate_reverse(ctx: sc.Ctx) -> None:
    ctx.new_session()
    ctx.finish_session(ask(ctx, 2).question, "gate-reverse")


@sc.scenario("gate-mutex", "Gate request 3: a question answered in the chat, no job", quick=False)
def gate_mutex(ctx: sc.Ctx) -> None:
    ctx.new_session()
    ctx.finish_session(ask(ctx, 3).question, "gate-mutex")


@sc.scenario("gate-rust", "Gate request 5: a web lookup answered in the chat", quick=False)
def gate_rust(ctx: sc.Ctx) -> None:
    ctx.new_session()
    ctx.finish_session(ask(ctx, 5).question, "gate-rust")


if __name__ == "__main__":
    extra = sys.argv[1:]
    sys.argv = [str(ROOT / "tests" / "live" / "suite.py"), "--only", "start,gate-sizes,gate-reverse,gate-mutex,gate-rust", *extra]
    sys.exit(suite.main())
