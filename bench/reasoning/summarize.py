#!/usr/bin/env python3
"""Tables per model from oneshot.py's results.jsonl (ported from output/ragionamento-2026-11-29/summarize.py):
per level, tasks solved over all attempts, median wall time, median time to the first answer token, median
thinking tokens and median tok/s, with the row numbers (1-based lines of results.jsonl); then per task the
verdict of every attempt by level. A label's attempts `<label>-r2`, `-r3` count with `<label>`.

usage: summarize.py [results.jsonl]   (default: output/reasoning-table/results.jsonl)
"""
import json, statistics as st, sys
from collections import defaultdict
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
ORDER = ["off", "none", "minimal", "low", "b384", "medium", "b1536", "high", "b4096", "xhigh", "max", "on"]


def base(label):
    head, sep, tail = label.rpartition("-r")
    return head if sep and tail.isdigit() else label


def median(xs):
    return round(st.median(xs), 1) if xs else None


def tables(lines):
    rows = [(i, json.loads(l)) for i, l in enumerate(lines, 1) if l.strip()]
    by = defaultdict(list)
    for i, r in rows:
        if r.get("valid", True):
            by[(base(r["label"]), r["level"])].append((i, r))
    labels = list(dict.fromkeys(base(r["label"]) for _, r in rows))
    out = []
    for label in labels:
        seen = [lv for (lb, lv) in by if lb == label]
        levels = sorted(seen, key=lambda lv: (ORDER.index(lv) if lv in ORDER else len(ORDER), seen.index(lv)))
        out += [f"\n## {label}\n",
                "| level | solved (all attempts) | median s | median first answer s | median thinking tokens | median tok/s | rows |",
                "|---|---:|---:|---:|---:|---:|---|"]
        for lv in levels:
            rs = by[(label, lv)]
            ok = sum(r["verdict"] == "pass" for _, r in rs)
            out.append(f"| {lv} | {ok}/{len(rs)} | {median([r['wall_s'] for _, r in rs])} | "
                       f"{median([r['first_answer_s'] for _, r in rs if r.get('first_answer_s')])} | "
                       f"{median([r['thinking_tokens'] for _, r in rs])} | {median([r['tok_s'] for _, r in rs if r.get('tok_s')])} | "
                       f"{','.join(str(i) for i, _ in rs)} |")
        tasks = sorted({r["task"] for (lb, _), rs in by.items() if lb == label for _, r in rs})
        out += ["", "| task | " + " | ".join(levels) + " |", "|---|" + "---|" * len(levels)]
        for t in tasks:
            cells = []
            for lv in levels:
                got = [r for _, r in by[(label, lv)] if r["task"] == t]
                cells.append(" ".join("✓" if r["verdict"] == "pass" else "✗" if r["verdict"] == "fail" else r["verdict"] for r in got) or "—")
            out.append(f"| {t} | " + " | ".join(cells) + " |")
    return "\n".join(out)


if __name__ == "__main__":
    path = Path(sys.argv[1]) if len(sys.argv) > 1 else ROOT / "output" / "reasoning-table" / "results.jsonl"
    print(tables(path.read_text().splitlines()))
