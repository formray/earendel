#!/usr/bin/env python3
"""Per-job reasoning report for the turn allowance A/B (0.5.0 s3, EARENDEL_ACTOR_THINK_TOKENS).

    python3 -B docs/0.5.0/s3-ab/thinking_report.py [--allowance N] <bench-quick run dir>...

For each run directory (output/bench-quick/<date>/<task>…, as the quick bench writes it) it reads
calls.jsonl, breakdown.json and run.json and prints one row per job: label, task, L3 outcome, wall
time, actor turns, actor time, total reasoning tokens, and the reasoning of turns 1–3 against the rest
(does the thinking move to later turns?). With --allowance it also lists every actor call whose
reasoning reached the allowance: its tool calls, whether it had none (an act-now turn follows and
the prompt is read again: a failure of the value), and the next call's cached prompt tokens.

Reasoning tokens are estimated per call as eval_count × thinking bytes / output bytes (the engine
reports output tokens, not their split).
"""
from __future__ import annotations

import argparse
import json
from pathlib import Path


def actor_calls(run: Path) -> list[dict]:
    calls = []
    for line in (run / "calls.jsonl").read_text().splitlines():
        x = json.loads(line)
        if x.get("path") != "/api/chat" or not x.get("tools"):
            continue
        thinking = x.get("thinking_bytes") or 0
        out = thinking + (x.get("content_bytes") or 0) + (x.get("tool_call_bytes") or 0)
        x["thinking_tokens"] = round((x.get("eval_count") or 0) * thinking / out) if out else 0
        x["seconds"] = (x.get("t_close") or x["t_open"]) - x["t_open"]
        calls.append(x)
    return calls


def names(call: dict) -> list[str]:
    return [c.get("name") if isinstance(c, dict) else str(c) for c in call.get("tool_calls") or []]


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("runs", nargs="+", type=Path)
    ap.add_argument("--allowance", type=int, default=None, help="tokens; a call at or past 95 %% of it counts as cut")
    args = ap.parse_args()
    print("label | task | L3 | wall s | turns | actor s | thinking tok | turns 1-3 | later | max turn")
    cut_rows = []
    for run in args.runs:
        try:
            label = json.loads((run / "breakdown.json").read_text()).get("label")
            outcome = json.loads((run / "run.json").read_text()).get("outcome")
            wall = json.loads((run / "breakdown.json").read_text())["breakdown"]["wall_s"]
        except (OSError, KeyError, ValueError) as e:
            print(f"{run}: unreadable ({e})")
            continue
        calls = actor_calls(run)
        tokens = [c["thinking_tokens"] for c in calls]
        early, later = sum(tokens[:3]), sum(tokens[3:])
        print(f"{label} | {run.name.split('-qwen')[0]} | {outcome} | {wall:.0f} | {len(calls)} | {sum(c['seconds'] for c in calls):.0f} | "
              f"{sum(tokens)} | {early} | {later} | {max(tokens, default=0)}")
        if args.allowance:
            for i, c in enumerate(calls):
                if c["thinking_tokens"] >= 0.95 * args.allowance:
                    nxt = calls[i + 1] if i + 1 < len(calls) else None
                    cut_rows.append((run.name, i + 1, c["thinking_tokens"], round(c["seconds"]), names(c), c.get("done_reason"),
                                     nxt.get("prompt_cached_count") if nxt else None, nxt.get("prompt_eval_count") if nxt else None,
                                     nxt.get("think") if nxt else None))
    if args.allowance:
        print(f"\ncalls at the allowance ({args.allowance}): run | turn | thinking tok | s | tool calls | done | next cached | next evaluated | next think")
        for row in cut_rows:
            flag = "  <- NO TOOL CALL (act-now follows)" if not row[4] else ""
            print(" | ".join(str(v) for v in row) + flag)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
