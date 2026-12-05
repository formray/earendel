#!/usr/bin/env python3
"""Session 1's quick bench (its run.py, copied from ai/050-measure) on this worktree's code.

    S3_QUICK_DIR=output/s3-ab/quick S3_BENCH_EXTRA="--no-brief" S3_EVIDENCE_ROOT=$PWD \
      python3 -B docs/0.5.0/s3-ab/quick_shim.py --model M --label L --tasks a,b --marker bench/run.py

- The copy lives in an ignored folder (S3_QUICK_DIR), so bench/run.py's committed-code check stays clean;
  its ROOT is set back to this worktree (runner, bench/run.py, results file).
- run.py passes a fixed set of flags to bench/run.py; the A/B also needs --no-brief: the flags in
  S3_BENCH_EXTRA are appended to bench.main's.
- S3_EVIDENCE_ROOT moves the jobs' evidence out of the primary checkout's shared output/ into this
  worktree's output/ (no folder of another session's run is touched).
`--marker bench/run.py` must be given here: run.py re-executes itself without it, and other sessions'
runners look for that text in the process list.
"""
import importlib.util
import os
import shlex
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[3]
RUN = Path(os.environ.get('S3_QUICK_DIR') or ROOT / 'output' / 's3-ab' / 'quick').resolve() / 'run.py'


def load(name, path):
    spec = importlib.util.spec_from_file_location(name, path)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def main():
    if not RUN.exists():
        raise SystemExit(f'{RUN} is missing: copy bench/quick from ai/050-measure first (ab.sh does)')
    if '--marker' not in sys.argv:
        raise SystemExit('pass --marker bench/run.py')
    quick = load('bench_quick_run', RUN)
    quick.ROOT = ROOT
    evidence = os.environ.get('S3_EVIDENCE_ROOT')
    patch(quick, shlex.split(os.environ.get('S3_BENCH_EXTRA', '')), Path(evidence).resolve() if evidence else None)
    return quick.main(sys.argv[1:])


def patch(quick, extra, evidence_root=None):
    """Make run.py's bench.main append `extra` to the flags it passes to bench/run.py, and its bench
    keep evidence under `evidence_root` when given."""
    original_load = quick.load

    def load_with_extra(name, path):
        module = original_load(name, path)
        if name == 'run_rust_for_quick':
            original_bench = module.load_bench

            def load_bench(*args, **kwargs):
                bench = original_bench(*args, **kwargs)
                if evidence_root is not None:
                    bench.EVIDENCE_ROOT = evidence_root
                original_main = bench.main
                bench.main = lambda argv=None: original_main(list(argv or []) + extra)
                return bench
            module.load_bench = load_bench
        return module

    quick.load = load_with_extra


if __name__ == '__main__':
    sys.exit(main())
