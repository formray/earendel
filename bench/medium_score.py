"""Score externally verified, paired Arc runs. Never load a model or read its answer text."""
import argparse
import hashlib
import json
import math
from pathlib import Path
import re
from statistics import median


def unique(pairs):
    if len(dict(pairs)) != len(pairs):
        raise ValueError("Duplicate JSON key")
    return dict(pairs)


SOURCE = Path(__file__).with_name("medium_profile_08.json").read_bytes()
SUITE = json.loads(SOURCE, object_pairs_hook=unique)
DIGEST = hashlib.sha256(SOURCE).hexdigest()
POLICY = SUITE["protocol"]
SETTINGS = {k: v for k, v in POLICY.items() if k not in {
    "runs", "orders", "workflows", "min_common_correct", "min_common_workflows", "max_swap_growth_gib"
}}
IDS = [c["id"] for c in SUITE["cases"]]
HARD = {c["id"] for c in SUITE["cases"] if "light_chat30_id" not in c}
WORK = set(POLICY["workflows"])
GIB = 2 ** 30


def require(ok, message):
    if not ok:
        raise ValueError(message)


def number(x):
    return type(x) in (float, int) and math.isfinite(x) and x > 0


def validate(data):
    """Refuse an incomplete cohort instead of timing a more favorable subset."""
    require(isinstance(data, dict) and data.get("suite_sha256") == DIGEST, "Unknown suite")
    models = data.get("models")
    require(isinstance(models, dict) and models and all(str(k).strip() for k in models), "Missing models")
    refs = data.get("references", {})
    require(isinstance(refs, dict) and all(t in SUITE["profiles"] and isinstance(k, str) and k in models
                                          for t, k in refs.items()), "Unknown reference")
    intervals, seen = [], set()
    for name in sorted(models):
        runs = models[name]
        require(isinstance(runs, list) and len(runs) == POLICY["runs"], f"{name}: need two passes")
        for i, run in enumerate(runs):
            require(isinstance(run, dict), f"{name}: invalid pass")
            settings = run.get("settings")
            require(json.dumps(settings, sort_keys=True) == json.dumps(SETTINGS, sort_keys=True),
                    f"{name}: unmatched runtime settings")
            files = run.get("sha256")
            require(isinstance(files, list) and files and
                    all(isinstance(s, str) and re.fullmatch("[0-9a-f]{64}", s) for s in files)
                    and len(files) == len(set(files)), f"{name}: missing or duplicate model part")
            require(files == runs[0]["sha256"], f"{name}: model changed between passes")
            start, end = run.get("start_ns"), run.get("end_ns")
            require(type(start) is int and type(end) is int and 0 <= start < end, f"{name}: invalid clock")
            intervals.append((start, end, name, i))
            require(type(run.get("rss_bytes")) is int and run["rss_bytes"] > 0 and
                    type(run.get("swap_growth_bytes")) is int and run["swap_growth_bytes"] >= 0 and
                    run.get("pressure") in ("normal", "warning", "critical"), f"{name}: missing memory samples")
            cases = run.get("cases")
            require(isinstance(cases, list) and all(isinstance(r, dict) for r in cases)
                    and [r.get("id") for r in cases] == (IDS if i == 0 else IDS[::-1]),
                    f"{name}: missing, duplicate or out of order case")
            for r in cases:
                label = name + " / " + r["id"]
                require(number(r.get("elapsed_ms")), f"{label}: missing duration")
                require(r.get("status") in ("complete", "refused", "truncated", "call_limit", "model_error"),
                        f"{label}: missing or inconclusive result")
                keys = ["correct", "autonomous"] if r["id"] in WORK else ["correct"]
                require(all(type(r.get(k)) is bool and (r["status"] == "complete" or not r[k]) for k in keys),
                        f"{label}: missing or contradictory verdict")
            require(sum(r["elapsed_ms"] for r in cases) <= (end-start) / 1e6 + len(IDS),
                    f"{name}: durations exceed the recorded interval")
        identity = frozenset(runs[0]["sha256"])
        require(identity not in seen, "Duplicate model identity")
        seen.add(identity)
    intervals.sort()
    require(all(a[1] <= b[0] for a, b in zip(intervals, intervals[1:])), "Overlapping runs")
    require([(r[2], r[3]) for r in intervals] == [(n, 0) for n in sorted(models)] +
            [(n, 1) for n in sorted(models, reverse=True)], "Unbalanced run order")


def paired(runs):
    pairs = list(zip(runs[0]["cases"], reversed(runs[1]["cases"])))
    correct = {a["id"] for a, b in pairs if a["correct"] and b["correct"]}
    autonomous = {a["id"] for a, b in pairs if a.get("autonomous") and b.get("autonomous")}
    autonomous &= WORK
    joint = correct & autonomous
    valid_times = (correct - WORK) | joint
    elapsed = {a["id"]: median((a["elapsed_ms"], b["elapsed_ms"])) for a, b in pairs
               if a["id"] in valid_times}
    stats = {
        "sha256": runs[0]["sha256"], "correct": len(correct), "multistep": len(correct & HARD), "autonomous": len(autonomous),
        "joint": len(joint), "rss_gib": max(r["rss_bytes"] for r in runs) / GIB,
        "failed_content": sorted(set(IDS) - correct), "failed_workflows": sorted(WORK - autonomous),
        "attempt_medians_ms": [median(r["elapsed_ms"] for r in run["cases"]) for run in runs],
        "pressure_ok": all(r["pressure"] == "normal" and
                           r["swap_growth_bytes"] <= POLICY["max_swap_growth_gib"] * GIB for r in runs),
        "disagreements": [a["id"] for a, b in pairs
                          if any(a.get(k) != b.get(k) for k in ("correct", "autonomous", "status"))],
    }
    return stats, elapsed


def normalized(value, bounds):
    target, limit = bounds
    return max(0, min(1, (limit - value) / (limit - target)))


def profile(stats, rule):
    reasons = [k for k in ("correct", "multistep", "autonomous", "joint") if stats[k] < rule["min_" + k]]
    rss, ms = stats["rss_gib"], stats["median_ms"]
    rb, tb = rule["rss_gib_target_limit"], rule["median_ms_target_limit"]
    if not stats["pressure_ok"]:
        reasons.append("pressure_or_swap")
    if rss > rb[1]:
        reasons.append("ram")
    if ms is not None and ms > tb[1]:
        reasons.append("speed")
    eligible = False if reasons else (None if ms is None else True)
    points = None
    if eligible:
        w = rule["weights"]
        points = (w["correct"] * stats["correct"] / len(IDS) + w["autonomy"] * stats["autonomous"] / len(WORK)
                  + w["ram"] * normalized(rss, rb) + w["speed"] * normalized(ms, tb))
    return {"eligible": eligible, "points": points, "failed": reasons}


def compare(stats, baseline, tier):
    """Measure an upgrade relative to an actual lower-tier reference, independently of profile fit."""
    if baseline is None or not baseline["pressure_ok"] or stats["median_ms"] is None:
        return None
    deltas = {k: stats[k] - baseline[k] for k in ("correct", "multistep", "joint")}
    rule = SUITE["comparison"][tier]
    if tier == "Medium":
        gain = (deltas["multistep"] >= rule["min_extra_multistep"] and
                deltas["joint"] >= rule["min_extra_joint"])
    else:
        gain = min(deltas.values()) >= 0 and max(deltas["multistep"], deltas["joint"]) >= rule["min_extra_multistep_or_joint"]
    return {"delta": deltas, "median_ms_delta": stats["median_ms"] - baseline["median_ms"],
            "rss_gib_delta": stats["rss_gib"] - baseline["rss_gib"], "quality_gain": gain,
            "worth_upgrade": gain and stats["profiles"][tier]["eligible"]}


def medium_value(stats, heavy, upgrade):
    if upgrade is None or heavy is None or not heavy["pressure_ok"]:
        return None
    rule = SUITE["comparison"]["medium_vs_heavy"]
    near = (stats["correct"] >= heavy["correct"] - rule["max_correct_loss"] and
            stats["joint"] >= heavy["joint"] - rule["max_joint_loss"])
    ram = 100 * (heavy["rss_gib"] - stats["rss_gib"]) / heavy["rss_gib"]
    time = 100 * (heavy["median_ms"] - stats["median_ms"]) / heavy["median_ms"]
    savings = ram >= rule["min_rss_saving_pct"] or time >= rule["min_time_saving_pct"]
    return {"rss_saving_pct": ram, "time_saving_pct": time, "near_heavy": near,
            "advantage": upgrade["worth_upgrade"] and near and savings}


def score(data):
    validate(data)
    pairs = {k: paired(runs) for k, runs in data["models"].items()}
    common = set.intersection(*(set(times) for _, times in pairs.values()))
    enough = len(common) >= POLICY["min_common_correct"] and len(common & WORK) >= POLICY["min_common_workflows"]
    models = {}
    for name, (stats, times) in pairs.items():
        stats["median_ms"] = median(times[k] for k in common) if enough else None
        stats["profiles"] = {tier: profile(stats, rule) for tier, rule in SUITE["profiles"].items()}
        models[name] = stats
    refs = {tier: models[key] for tier, key in data.get("references", {}).items()}
    for stats in models.values():
        stats["upgrade"] = {tier: compare(stats, refs.get(lower), tier)
                            for tier, lower in (("Medium", "Light"), ("Heavy", "Medium"))}
        stats["medium_value"] = medium_value(stats, refs.get("Heavy"), stats["upgrade"]["Medium"])
    return {"suite_sha256": DIGEST, "common_ids": sorted(common), "comparable_time": enough,
            "references": data.get("references", {}), "models": models}


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("input", type=Path)
    try:
        report = score(json.loads(parser.parse_args().input.read_bytes(), object_pairs_hook=unique))
        print(json.dumps(report, ensure_ascii=False, indent=2, allow_nan=False))
    except (OSError, ValueError, OverflowError) as error:
        parser.error(str(error))
