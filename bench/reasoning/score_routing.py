#!/usr/bin/env python3
"""Score the router's live answers (`live_routing_sets` in host/crates/host/src/chat_agent/rule_tests.rs, one JSON
line per case; ported from output/ragionamento-2026-11-29/score_routing.py). A case is right when the route
(and, for develop, the runtime) is the expected one or in its `accept` list; rows the rules decided are counted
apart from the model's own choices.

usage: score_routing.py <routing.jsonl>...
"""
import json, statistics, sys


def right(row):
    e = row["expected"]; got = row["route"]
    outcome = "develop_unknown" if got == "develop" and row.get("runtime") in (None, "unknown") else got
    return outcome in e.get("accept", []) or (outcome == e["route"] and (e["route"] != "develop" or e.get("runtime") in (None, row.get("runtime"))))


def score(rows):
    by = {}
    for r in rows:
        s = by.setdefault(r["set"], {"n": 0, "ok": 0, "model": 0, "secs": [], "wrong": []})
        ok = right(r)
        s["n"] += 1; s["ok"] += ok; s["model"] += r.get("source") == "model"; s["secs"].append(r["seconds"])
        if not ok:
            e = r["expected"]
            s["wrong"].append(f'{r["id"]}: expected {e["route"]}/{e.get("runtime")} -> {r["route"]}/{r.get("runtime")} ({r.get("source")})')
    return by


if __name__ == "__main__":
    for path in sys.argv[1:]:
        for name, s in score([json.loads(l) for l in open(path) if l.strip()]).items():
            secs = sorted(s["secs"])
            print(f'{path} {name}: {s["ok"]}/{s["n"]} right, {s["model"]} chosen by the model, '
                  f'median {statistics.median(secs):.2f} s, p90 {secs[max(int(0.9 * len(secs)) - 1, 0)]:.2f} s')
            for w in s["wrong"]:
                print("   ", w)
