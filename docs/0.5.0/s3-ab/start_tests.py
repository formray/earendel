#!/usr/bin/env python3
"""What the job's start-of-job test run costs on a real project (session 3, 0.5.0).

Before the first model turn, `run_turns` awaits `measure_existing_tests` (host/crates/job/src/
tool_loop.rs, tool_loop/finish.rs): on a Python project, or a continued generic one, it runs every
`test_*.py` / `*_test.py` of the project with `EXISTING_TESTS_CODE`, up to 300 s, from build/, with
the open level's `python3` (the person's PATH, not the project's .venv). Nothing else happens in
between, so the time to the first turn with the run minus without it is this run's duration. This
script times exactly that command on an APFS clone of the project, without the engine.

    python3 -B docs/0.5.0/s3-ab/start_tests.py --project <path> [--runs 3] [--python <exe>] [--force]

It refuses to run when the Mac is not quiet (1-minute load over 4, or a bench, a check.sh or a cargo
test running) unless --force: the numbers would not mean anything. The clone goes to this session's
scratchpad and is removed after the runs. Output: output/s3-start-tests/<stamp>.jsonl.
"""
from __future__ import annotations

import argparse
import json
import os
import re
import shutil
import subprocess
import sys
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parents[3]
SCRATCH = Path(os.environ.get("S3_SCRATCH", "/private/tmp/claude-501/s/397412898272/scratchpad"))
LIMIT_S = 300.0


def existing_tests_code() -> str:
    """The host's own command text, read from the source so the two cannot drift."""
    source = (ROOT / "host/crates/job/src/tool_loop.rs").read_text()
    literal = re.search(r'const EXISTING_TESTS_CODE: &str = "((?:[^"\\]|\\.)*)";', source).group(1)
    return json.loads(f'"{literal}"')


def is_existing_test(path: str) -> bool:
    """`tool_loop::is_existing_test`."""
    name = path.rsplit("/", 1)[-1]
    hidden = any(p.startswith(".") or p in ("build", "__pycache__") for p in path.split("/"))
    return not hidden and name.endswith(".py") and (name.startswith("test_") or name.endswith("_test.py"))


def test_files(project: Path) -> list[str]:
    found = []
    for folder, dirs, files in os.walk(project):
        dirs[:] = [d for d in dirs if not d.startswith(".") and d not in ("build", "__pycache__")]
        rel = os.path.relpath(folder, project)
        found += [f if rel == "." else f"{rel}/{f}" for f in files]
    return sorted(p for p in found if is_existing_test(p))


def busy() -> str | None:
    load = os.getloadavg()[0]
    if load > 4:
        return f"load {load:.1f}"
    ps = subprocess.run(["ps", "-axo", "command"], capture_output=True, text=True).stdout
    for mark in ("bench/run", "developer_evaluation", "scripts/check.sh", "cargo test", "cargo build", "chat_live.py"):
        if mark in ps:
            return f"running: {mark}"
    return None


def one_run(clone: Path, files: list[str], python: str) -> dict:
    build = clone / "build"
    build.mkdir(exist_ok=True)
    started = time.monotonic()
    try:
        done = subprocess.run([python, "-B", "-c", existing_tests_code(), *files], cwd=build,
                              capture_output=True, text=True, timeout=LIMIT_S)
        code, timed_out, out = done.returncode, False, done.stdout + "\n" + done.stderr
    except subprocess.TimeoutExpired as e:
        code, timed_out = None, True
        out = (e.stdout or b"").decode(errors="replace") + "\n" + (e.stderr or b"").decode(errors="replace")
    seconds = time.monotonic() - started
    ran = re.findall(r"^Ran (\d+) tests? in", out, re.M)
    summary = re.findall(r"^(OK.*|FAILED \(.*\))$", out, re.M)
    return {"seconds": round(seconds, 2), "exit_code": code, "timed_out": timed_out,
            "ran": int(ran[-1]) if ran else None, "summary": summary[-1] if summary else None,
            "passed_by_host_rule": code == 0, "tail": out.strip()[-1500:]}


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--project", required=True, type=Path)
    ap.add_argument("--runs", type=int, default=3)
    ap.add_argument("--python", default=shutil.which("python3"), help="default: python3 on PATH, as the open level")
    ap.add_argument("--force", action="store_true")
    args = ap.parse_args()
    if (reason := busy()) and not args.force:
        print(f"not quiet ({reason}); rerun on a quiet Mac or pass --force", file=sys.stderr)
        return 2
    files = test_files(args.project)
    stamp = time.strftime("%Y%m%dT%H%M%S")
    out = ROOT / "output" / "s3-start-tests" / f"{stamp}.jsonl"
    out.parent.mkdir(parents=True, exist_ok=True)
    print(f"{len(files)} test files; python {args.python}; output {out}")
    for n in range(1, args.runs + 1):
        clone = SCRATCH / f"start-tests-{stamp}-{n}"
        subprocess.run(["cp", "-c", "-R", str(args.project), str(clone)], check=True)
        try:
            row = {"run": n, "project": str(args.project), "files": len(files), "python": args.python,
                   "load_1m": round(os.getloadavg()[0], 1), **one_run(clone, files, args.python)}
        finally:
            assert clone.resolve().is_relative_to(SCRATCH.resolve())
            shutil.rmtree(clone)
        with out.open("a") as f:
            f.write(json.dumps(row) + "\n")
        print(f"run {n}: {row['seconds']} s, exit {row['exit_code']}, timed out {row['timed_out']}, ran {row['ran']}, {row['summary']}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
