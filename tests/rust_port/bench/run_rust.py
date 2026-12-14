"""Arc Bench on the Rust host: bench/run.py with the developer job run by `earendel-job-runner`.

    python3 tests/rust_port/bench/run_rust.py --task <id|ids|quick|all> --model <tag> [--loop tool] [--offline]

The same tasks, hidden verifiers, outcome classification and evidence layout as bench/run.py:
its `main` runs unchanged, with `run_task`'s `job_runner` replaced by `rust_job` (the job in Rust,
everything around it Python, exactly as `run_job` returns it). bench/run.py's refusals stay: no
concurrent inference run, a lock on the evidence folder, committed code only (`--allow-dirty` to
override, recorded as `<sha>-dirty`); this wrapper adds `host/` and `tests/rust_port/bench/` to the
committed-code check and builds the runner from the checkout before the first task.

Results go to docs/rust-migration/bench/rust-results.jsonl with `"host": "rust"`; evidence to
output/rust-migration/bench-rust/ in the primary checkout. Chat-kind tasks (the chat path, not a
developer job) are skipped: the Rust runner does not run them.

The endpoint is bench/run.py's (`OLLAMA_URL`, default http://127.0.0.1:11434); the runner reads
the same variable. Tests point it at a fake server (tests/rust_port/bench/compare.py).
"""
import asyncio
import importlib.util
import json
import os
from pathlib import Path
import subprocess
import sys
import time

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[2]
RESULTS = ROOT / 'docs' / 'rust-migration' / 'bench' / 'rust-results.jsonl'
HOST = ROOT / 'host'
DEFAULT_BINARY = HOST / 'target' / 'release' / 'earendel-job-runner'
PY = '\x00py'


def load_bench():
    """bench/run.py as a module (its code unchanged)."""
    spec = importlib.util.spec_from_file_location('bench_run', ROOT / 'bench' / 'run.py')
    bench = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(bench)
    return bench


def decode(value):
    """The runner's tagged values (earendel_core pyobj) as the Python values run_job returns."""
    if isinstance(value, list):
        return [decode(item) for item in value]
    if not isinstance(value, dict):
        return value
    kind = value.get(PY)
    if kind is None:
        return {key: decode(item) for key, item in value.items()}
    if kind == 'tuple':
        return tuple(decode(item) for item in value['items'])
    if kind in ('bytes', 'bytearray'):
        return bytes.fromhex(value['hex'])
    if kind == 'float':
        return float(value['repr'])
    if kind == 'str':
        return ''.join(map(chr, value['units']))
    if kind == 'set':
        return {decode(item) for item in value['items']}
    if kind == 'dict':
        return {decode(key): decode(item) for key, item in value['items']}
    return value.get('repr', '')


def make_job_runner(bench, binary, options):
    """An async `run_job(task, request, model, loop, project, evidence, log)` for run_task."""

    async def rust_job(task, request, model, loop, project, evidence, log):
        if task.get('kind') == 'chat':
            raise bench.HarnessError('chat tasks run the chat path, not a developer job: not on the Rust runner')
        spec = {'request': request, 'task': {key: task.get(key) for key in ('language', 'graphical', 'desktop')},
                'model': model, 'loop': loop, 'project': str(project), 'python': str(Path(sys.executable).resolve()),
                'scripts_dir': str(ROOT / 'scripts'), 'review_model': bench.REVIEW_MODEL, 'brief': bench.BRIEF,
                'acceptance': bench.ACCEPTANCE, 'shell': bench.SHELL, 'delegate': bench.DELEGATE, 'ollama_url': bench.ollama_url(),
                **options}
        stderr = open(evidence / 'runner-stderr.log', 'wb')
        try:
            # A bench run reads none of the person's learned skills and learns nothing (switch off).
            env = {**os.environ, 'EARENDEL_SKILL_LEARNING': '0'}
            process = await asyncio.create_subprocess_exec(str(binary), stdin=asyncio.subprocess.PIPE,
                                                           stdout=asyncio.subprocess.PIPE, stderr=stderr,
                                                           limit=256 * 1024 * 1024, env=env)
            process.stdin.write(json.dumps(spec).encode())
            process.stdin.close()
            started, final = time.monotonic(), None
            while line := await process.stdout.readline():
                event = json.loads(line)
                kind = event.get('event')
                if kind == 'started':
                    started = time.monotonic()
                elif kind == 'log':
                    log(event['text'])
                elif kind == 'notify':
                    log(f'{(time.monotonic() - started) / 60:6.1f} min  {event["text"]}')
                elif kind in ('result', 'harness_error', 'exception'):
                    final = event
            code = await process.wait()
        finally:
            stderr.close()
        if final is None:
            raise bench.HarnessError(f'earendel-job-runner exited {code} without a result '
                                     f'(see {evidence / "runner-stderr.log"})')
        transcript = decode(final.get('transcript'))
        if transcript:
            bench.write_json(evidence / 'transcript.json', transcript)
        if final['event'] == 'harness_error':
            raise bench.HarnessError(final['message'])
        if final['event'] == 'exception':
            raise type(final['type'], (Exception,), {})(final['message'])
        result = decode(final['result'])
        payload = result.pop('payload', None)
        if payload and result.get('name'):
            (evidence / Path(result['name']).name).write_bytes(payload)
        return result

    return rust_job


def dirty_rust(root=ROOT):
    status = subprocess.run(['git', 'status', '--porcelain', '--', 'host', 'tests/rust_port/bench'], cwd=root,
                            capture_output=True, text=True).stdout
    return [line for line in status.splitlines() if line.strip()]


def build(host=HOST):
    """The runner and the migration runner it uses, from this checkout."""
    done = subprocess.run(['cargo', 'build', '--release', '-p', 'earendel-job', '--bin', 'earendel-job-runner',
                           '-p', 'earendel-data', '--bin', 'earendel-migrate'], cwd=host)
    if done.returncode != 0:
        raise SystemExit('cargo build of earendel-job-runner failed')


def install(bench, binary, results=RESULTS, out_root=None, options=None):
    """Point bench/run.py's run_task at the Rust runner; returns the wrapped run_task."""
    out_root = out_root or bench.EVIDENCE_ROOT / 'output' / 'rust-migration' / 'bench-rust'
    runner = make_job_runner(bench, binary, options or {})
    original_run_task, original_append, original_load = bench.run_task, bench.append_result, bench.load_tasks

    def append_result(path, line):
        original_append(path, {**line, 'host': 'rust'})

    def load_tasks(selector, *args, **kwargs):
        tasks = original_load(selector, *args, **kwargs)
        for task in tasks:
            if task.get('kind') == 'chat':
                print(f'skip {task["id"]}: chat tasks are not developer jobs; earendel-job-runner does not run them')
        return [task for task in tasks if task.get('kind') != 'chat']

    def run_task(task, **kwargs):
        kwargs = {**kwargs, 'job_runner': runner, 'out_root': out_root, 'results': results}
        line = original_run_task(task, **kwargs)
        evidence = Path(line['evidence'])
        evidence = evidence if evidence.is_absolute() else bench.EVIDENCE_ROOT / evidence
        line = {**line, 'host': 'rust'}
        bench.write_json(evidence / 'run.json', line)
        return line

    bench.run_task, bench.append_result, bench.load_tasks = run_task, append_result, load_tasks
    return run_task


def strip_marker(argv):
    """`--marker bench/run.py` only puts that text in this process's command line, so other
    sessions' bench/run.py (ACTIVE_PATTERN) see this run as an inference run and wait."""
    out, skip = [], False
    for item in argv:
        if skip:
            skip = False
        elif item == '--marker':
            skip = True
        elif not item.startswith('--marker='):
            out.append(item)
    return out


def main(argv=None):
    argv = list(sys.argv[1:] if argv is None else argv)
    argv = strip_marker(argv)
    binary = Path(os.environ.get('EARENDEL_JOB_RUNNER') or DEFAULT_BINARY)
    if '--allow-dirty' not in argv and dirty_rust():
        raise SystemExit('uncommitted changes in host/ or tests/rust_port/bench/ (a benchmark must run committed '
                         'code):\n  ' + '\n  '.join(dirty_rust()) + '\ncommit them or pass --allow-dirty')
    if not os.environ.get('EARENDEL_JOB_RUNNER'):
        build()
    if not binary.is_file():
        raise SystemExit(f'no runner at {binary}')
    RESULTS.parent.mkdir(parents=True, exist_ok=True)
    bench = load_bench()
    install(bench, binary)
    return bench.main(argv)


if __name__ == '__main__':
    sys.exit(main())
