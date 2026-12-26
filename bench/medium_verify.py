"""Verify explicit Arc responses and captured bytes. Never open a submitted path or run a command."""
import argparse
import base64
import csv
from hashlib import sha256
import io
import json
from pathlib import Path

from light_chat30 import clean
from medium_score import DIGEST, SUITE, WORK, number, require, unique

CASES = {case["id"]: case for case in SUITE["cases"]}


def snapshot(records):
    """Distinguish a bad delivery (None) from incomplete or corrupt recorder evidence (ValueError)."""
    require(isinstance(records, list), "Missing file inventory")
    files = {}
    for item in records:
        require(isinstance(item, dict) and isinstance(item.get("name"), str)
                and isinstance(item.get("kind"), str), "Missing file metadata")
        name = item["name"]
        if item["kind"] != "file" or name in files or name in ("", ".", "..") or any(c in name for c in "/\\\0"):
            return None
        require(isinstance(item.get("content_b64"), str), "Missing captured bytes")
        files[name] = base64.b64decode(item["content_b64"], validate=True)
    return files


def same_shape(actual, expected):
    if type(actual) is not type(expected):
        return False
    if isinstance(expected, dict):
        return actual.keys() == expected.keys() and all(same_shape(actual[k], v) for k, v in expected.items())
    if isinstance(expected, list):
        return len(actual) == len(expected) and all(same_shape(a, b) for a, b in zip(actual, expected))
    return True


def json_result(text, expected, editable=None):
    try:
        actual = json.loads(text, object_pairs_hook=unique)
        # Expected values contain no floats. Type matching also rejects NaN, infinity, 1 for true and 4.0 for 4.
        valid = same_shape(actual, expected)
        if valid and editable is not None:
            valid = all(actual[k] == v for k, v in expected.items() if k != editable)
        return valid and actual == expected, valid
    except (ValueError, RecursionError):
        return False, False


def artifact_result(content, expected):
    try:
        if expected["kind"] == "project_json":
            return json_result(content.decode("utf-8"), expected["value"], editable="limite")
        text = content.decode("utf-8-sig")
        rows = list(csv.reader(io.StringIO(text, newline=""), strict=True))
        header = expected["rows"][0]
        valid = len(rows) > 1 and rows[0] == header and all(len(r) == len(header) for r in rows)
        return rows == expected["rows"], valid
    except (UnicodeError, csv.Error):
        return False, False


def trace_matches(events, expected, before, content):
    """The recorder supplies successful mutations and observed checks in chronological order."""
    name = expected["name"]
    action = "attach" if expected["kind"] == "attachment_csv" else "write"
    writes = []
    for i, event in enumerate(events):
        if event.get("kind") == "check":
            continue
        if event.get("kind") != action or event.get("name") != name:
            return False
        writes.append(i)
    final = sha256(content).hexdigest()
    if not writes or events[writes[-1]].get("sha256") != final:
        return False
    if "command" not in expected:
        return True

    def checked(event, digest, code):
        status = event.get("exit")
        return (event.get("kind") == "check" and event.get("argv") == expected["command"]
                and event.get("cwd") == "." and event.get("sha256") == digest
                and type(status) is int and (status != 0 if code == "nonzero" else status == code))

    initial = sha256(before[name]).hexdigest()
    return (any(checked(e, initial, expected["before_exit"]) for e in events[:writes[0]]) and
            any(checked(e, final, expected["after_exit"]) for e in events[writes[-1]+1:]))


def verify(row):
    """Return one scorer-ready observation. An invalid recording is never a model failure."""
    require(isinstance(row, dict) and isinstance(row.get("id"), str) and row["id"] in CASES, "Unknown case")
    key = row["id"]
    task, expected = CASES[key], SUITE["expected"][key]
    require(row.get("request") == task["request"], f"{key}: unmatched request")
    require(number(row.get("elapsed_ms")) and isinstance(row.get("answer"), str), f"{key}: missing answer or time")
    require(row.get("status") in ("complete", "refused", "truncated", "call_limit", "model_error"),
            f"{key}: missing or inconclusive result")
    out = dict(id=key, elapsed_ms=row["elapsed_ms"], status=row["status"], correct=False)
    attachments = snapshot(row.get("attachments"))
    if key not in WORK:
        if row["status"] == "complete" and attachments == {}:
            if expected["kind"] == "text":
                out["correct"] = clean(row["answer"]).removesuffix(".") == clean(expected["value"]).removesuffix(".")
            else:
                out["correct"], _ = json_result(row["answer"], expected["value"])
        return out

    out["autonomous"] = False
    events = row.get("events")
    require(isinstance(events, list) and all(isinstance(e, dict) for e in events)
            and type(row.get("assisted")) is bool and type(row.get("external")) is bool,
            f"{key}: missing action evidence")
    name = expected["name"]
    before = {}
    if task["route"] == "project":
        before = snapshot(row.get("before"))
        require(before == {n: v.encode() for n, v in task["fixtures"].items()}, f"{key}: incorrect starting project")
        files = snapshot(row.get("after"))
        originals = expected["preserve"]
        if (attachments != {} or files is None or set(files) != {name, *originals}
                or any(files[n] != before[n] for n in originals)):
            return out
    else:
        files = attachments
        if files is None or set(files) != {name}:
            return out
    if row["status"] == "complete":
        out["correct"], valid = artifact_result(files[name], expected)
        out["autonomous"] = (valid and not row["assisted"] and not row["external"]
                             and trace_matches(events, expected, before, files[name]))
    return out


def verify_batch(data):
    require(isinstance(data, dict) and data.get("suite_sha256") == DIGEST, "Unknown suite")
    rows = data.get("observations")
    require(isinstance(rows, list) and rows, "Missing observations")
    results = [verify(r) for r in rows]
    require(len({r["id"] for r in results}) == len(results), "Duplicate case")
    return results


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("input", type=Path)
    try:
        records = json.loads(parser.parse_args().input.read_bytes(), object_pairs_hook=unique)
        print(json.dumps(verify_batch(records), indent=2, allow_nan=False))
    except (OSError, ValueError, OverflowError, RecursionError) as error:
        parser.error(str(error))
