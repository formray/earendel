#!/usr/bin/env python3
"""Session 3's five unseen chat requests (chat-requests.md), sent through the running Earendel.app by
the project's live kit (tests/live: accessibility and key events posted to the app's pid, never the
person's pointer or keyboard).

    python3 docs/0.5.0/s3-ab/chat_live.py --launch dist/s3-thin-harness/Earendel.app --relaunch
    python3 docs/0.5.0/s3-ab/chat_live.py --dry-run

It adds four scenarios to the live suite and runs them with `start`: the suite's own preflight, lock,
report, cleanup of its «[prova]» sessions and swap check apply unchanged. Every message carries the
suite's «[prova]» prefix (its safety rule); the words after it are the request as written.

Per request it records what the host logged (route, end, outcome), the longest silence between the
host's events for it while it ran (the progress a person sees comes from them), and a copy of the
project it wrote, taken before the session is deleted. The person's checks on unseen data are done
afterwards, by hand, on those copies (chat-requests.md says what each one is).
Output: output/s3-chat/<run id>/ (ignored by git), next to the suite's report in output/live/.
"""
from __future__ import annotations

import json
import shutil
import sys
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parents[3]
sys.path.insert(0, str(ROOT / "tests" / "live"))

import scenarios as sc  # noqa: E402
import suite  # noqa: E402
from livekit import SUPPORT  # noqa: E402

PROJECTS = SUPPORT / "Projects"
JOB_TIMEOUT_S = 5400  # no cap on a slow model's job (founder 2026-11-29): this is only how long the suite waits
CHAT_TIMEOUT_S = 600
SILENCE_LIMIT_S = 60

REQUESTS = {
    1: "Make a Rust command-line program that takes a duration like 1h30m, 45s or 2h5m10s and prints the "
       "total number of seconds. Malformed input should give a clear error and a non-zero exit code. Add cargo tests.",
    2: "Also accept days, like 2d3h, and add a --clock flag that prints the result as h:mm:ss instead.",
    3: "Mi serve uno script Python che legge un file .ics esportato dal calendario e stampa gli eventi dei "
       "prossimi 7 giorni, in ordine di data, con giorno, ora d'inizio e titolo.",
    4: "Spiegami in breve cosa fa git rebase --onto e quando conviene usarlo al posto di un merge.",
    5: "Build a single-page tip calculator in plain HTML and JavaScript: bill amount, a tip percentage slider, "
       "number of people, and what each person pays, updating as I type.",
}
EXPECTED_ROUTE = {1: "develop", 2: "develop", 3: "develop", 4: "chat", 5: "develop"}


def projects_now() -> dict[str, float]:
    found = {}
    for path in PROJECTS.glob("*/progetto-*"):
        try:
            found[str(path)] = max([path.stat().st_mtime] + [p.stat().st_mtime for p in path.rglob("*") if p.is_file()][:5000])
        except OSError:
            continue
    return found


def longest_silence_s(ctx: sc.Ctx, request_id: str | None) -> float | None:
    """The longest gap between two host events of this request, from its route to its end."""
    if not request_id:
        return None
    times = sorted(float(r["timestamp"]) for r in ctx.events.all_records()
                   if r.get("request_id") == request_id and r.get("timestamp") is not None)
    return max((b - a for a, b in zip(times, times[1:])), default=0.0) if len(times) > 1 else None


def out_dir(ctx: sc.Ctx) -> Path:
    path = ROOT / "output" / "s3-chat" / ctx.run_id
    path.mkdir(parents=True, exist_ok=True)
    return path


def ask(ctx: sc.Ctx, number: int) -> sc.Turn:
    before = projects_now()
    started = time.time()
    timeout = CHAT_TIMEOUT_S if EXPECTED_ROUTE[number] == "chat" else JOB_TIMEOUT_S
    turn = ctx.send(REQUESTS[number], timeout=timeout)
    silence = longest_silence_s(ctx, turn.request_id)
    after = projects_now()
    touched = sorted((p for p, m in after.items() if p not in before or m > before[p] or m >= started), key=lambda p: -after[p])
    copy = None
    if touched and not ctx.d.dry:
        copy = out_dir(ctx) / f"request-{number}-project"
        if copy.exists():
            copy = out_dir(ctx) / f"request-{number}-project-{int(time.time())}"
        shutil.copytree(touched[0], copy, ignore=shutil.ignore_patterns("target", "node_modules", ".venv", "__pycache__"))
    row = {"request": number, "text": turn.question, "request_id": turn.request_id, "route": turn.route,
           "route_source": turn.route_source, "expected_route": EXPECTED_ROUTE[number], "outcome": turn.outcome,
           "total_s": None if turn.total_ms is None else round(turn.total_ms / 1000, 1),
           "longest_silence_s": None if silence is None else round(silence, 1),
           "projects_touched": touched, "project_copy": str(copy) if copy else None,
           "answer_start": turn.answer[:2000]}
    if not ctx.d.dry:
        with (out_dir(ctx) / "turns.jsonl").open("a") as f:
            f.write(json.dumps(row, ensure_ascii=False) + "\n")
    ctx.check(f"request {number}: route {EXPECTED_ROUTE[number]}", turn.route == EXPECTED_ROUTE[number], turn.summary())
    ctx.check(f"request {number}: turn succeeded", turn.outcome == "succeeded", turn.outcome or "no terminal event")
    if EXPECTED_ROUTE[number] == "develop":
        ctx.check(f"request {number}: no silence over {SILENCE_LIMIT_S} s while it ran",
                  silence is not None and silence <= SILENCE_LIMIT_S, f"longest {silence}")
        ctx.check(f"request {number}: a project was written", bool(touched) or ctx.d.dry, "; ".join(touched[:3]))
    return turn


@sc.scenario("s3-duration", "S3 requests 1 and 2: a Rust CLI, then a follow-up in the same chat", quick=False)
def s3_duration(ctx: sc.Ctx) -> None:
    ctx.new_session()
    first = ask(ctx, 1)
    ask(ctx, 2)
    ctx.finish_session(first.question, "s3-duration")


@sc.scenario("s3-ics", "S3 request 3 (IT): a Python .ics reader", quick=False)
def s3_ics(ctx: sc.Ctx) -> None:
    ctx.new_session()
    ctx.finish_session(ask(ctx, 3).question, "s3-ics")


@sc.scenario("s3-rebase", "S3 request 4 (IT): a question answered in the chat, no job", quick=False)
def s3_rebase(ctx: sc.Ctx) -> None:
    ctx.new_session()
    ctx.finish_session(ask(ctx, 4).question, "s3-rebase")


@sc.scenario("s3-tip", "S3 request 5: a single-page tip calculator", quick=False)
def s3_tip(ctx: sc.Ctx) -> None:
    ctx.new_session()
    ctx.finish_session(ask(ctx, 5).question, "s3-tip")


if __name__ == "__main__":
    extra = sys.argv[1:]
    only = "start,s3-duration,s3-ics,s3-rebase,s3-tip"
    sys.argv = [str(ROOT / "tests" / "live" / "suite.py"), "--only", only, *extra]
    sys.exit(suite.main())
