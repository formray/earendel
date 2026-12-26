"""Audit both passes from light_compare.py. Emit the Settings data only after every check."""
from pathlib import Path
import argparse
import hashlib
import json
import statistics
from light_compare import CASES, WEATHER


def request_id(i):
    # Reconstruct the expected request independently of the model runner.
    payload = {"model": "light-local", "temperature": 0, "max_tokens": 512,
               "messages": [{"role": "user", "content": CASES[i-1][0]}],
               "chat_template_kwargs": {"enable_thinking": False}, "seed": 42, "stream": False}
    if i in (10, 11, 12):
        payload["tools"] = [WEATHER]
    return hashlib.sha256(json.dumps(payload, sort_keys=True).encode()).hexdigest()


def validate(data, pin):
    if (data["sha256"] != pin["sha256"] or data["file"] != pin["file"]
            or data["limit"] != 512 or data["context"] != 32768
            or data["thinkingRequested"] is not False or not data.get("ended")
            or not data["samples"] or not data.get("warmup")):
        raise ValueError(f"{pin['name']}: unexpected weights, limits or incomplete run")
    if len(data["answers"]) != len(CASES):
        raise ValueError("Incomplete task set")
    for i, a in enumerate(data["answers"], 1):
        if (a["case"] != i or a["requestSha256"] != request_id(i)
                or not 0 <= a["outputTokens"] <= 512 or a["promptTokens"] <= 0
                or a["ms"] <= 0 or not isinstance(a["success"], bool)
                or a["finish"] not in ("stop", "length", "tool_calls")
                or (a["finish"] == "length" and a["success"])):
            raise ValueError(f"{pin['name']}: case {i} has mismatched inputs or invalid output")


def summarize(pin, a, b):
    for run in (a, b):
        validate(run, pin)
    if a["meta"] != b["meta"] or a["ended"] > b["started"] or a["started"] == b["started"]:
        raise ValueError("Different metadata, overlapping or duplicate trials")
    rows = a["answers"] + b["answers"]
    ok = [x["success"] and y["success"] for x, y in zip(a["answers"], b["answers"])]
    meta = a["meta"]
    count = meta["n_params"]
    return dict(name=pin["name"], size=pin["size"], sha256=pin["sha256"],
                paramsB=round(count/1e9, 3), bitsPerWeight=round(8*meta["size"]/count, 2),
                matches=sum(ok), total=len(ok), strict=sum(ok[:12]), tools=sum(ok[9:11]),
                promptTokens=sum(row["promptTokens"] for row in rows),
                avoidedTool=not (a["answers"][11]["toolNames"] or b["answers"][11]["toolNames"]),
                reasoningCount=sum(row.get("reasoning", False) for row in rows),
                truncated=sum(row["finish"] == "length" for row in rows),
                medianMs=round(statistics.median(row["ms"] for row in rows), 2),
                rssGB=round(max(s[1] for s in a["samples"] + b["samples"])/1e9, 3))


def table(root, quant="Q4_K_M"):
    suffix = {"Q4_K_M": "q4", "Q8_0": "q8"}[quant]
    pins = json.loads(Path(__file__).with_name(f"light_{suffix}_20261225.json").read_text())
    if (len({p["sha256"] for p in pins.values()}) != len(pins)
            or not all(p["file"].endswith("-" + quant + ".gguf") for p in pins.values())):
        raise ValueError("Duplicate weights or incompatible format")
    result = []
    for key, pin in pins.items():
        runs = [json.loads((root / f"{key}-{n}.json").read_text()) for n in (1, 2)]
        result.append(dict(quant=quant, **summarize(pin, *runs)))
    return result


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("folder", type=Path)
    parser.add_argument("--settings", type=Path, help="update the data array in lightTrials25.ts")
    args = parser.parse_args()
    trials = table(args.folder) + table(args.folder / "q8", "Q8_0")
    if args.settings:
        marker = "export const lightTrials25: LightTrial25[] = "
        source, sep, _ = args.settings.read_text().partition(marker)
        if not sep or args.settings.name != "lightTrials25.ts":
            raise ValueError("Not the Light comparison data module")
        args.settings.write_text(source + sep + "[\n" + "".join(
            "  " + json.dumps(row) + ",\n" for row in trials) + "];\n")
    print(json.dumps(trials, indent=2))
