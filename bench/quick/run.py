#!/usr/bin/env python3
"""Quick bench (0.5.0): the quick task set on one model, with where each job's time went.

    python3 bench/quick/run.py --model qwen3.6:35b-coding [--label inkling-q8] [--tasks id,id] [--repeat 2]

The developer job runs as every Arc Bench run does (tests/rust_port/bench/run_rust.py: the Rust job
runner, the hidden L3 verifiers, bench/run.py's refusals and outcome rules), with three additions:

1. Every model request goes through a measuring relay (bench/quick/proxy.py) that times it and keeps
   the engine's own counts. The job finds it through OLLAMA_URL and EARENDEL_ENGINE_PORT.
2. Each result line carries `quick`: the run id and label, the model the engine really served (title,
   quantisation, file digest, context, read from the engine), the job's time breakdown
   (bench/quick/breakdown.py) and what could have disturbed it.
3. A run disturbed by other inference on the Mac (the engine answered more requests than this job
   sent), by another bench, or by a model change is recorded with outcome `invalid`, never `fail`;
   bench/report.py counts only pass and fail. Rerun it.

Jobs run as the app runs them where the runner can: the Mac's own terminal and, like the app's
default, helpers on (`--no-delegate` turns them off) and no separate brief before the tool loop
(the app's jobs skip it since 0.5.0; `--brief` brings it back, and the line records `settings.brief`).
Older lines have no `brief` setting; compare.py reads it from their calls. The line's `model` names the model and its
quantisation («Inkling 2 Mini Q8_0»); `engine_tag` keeps the name the job called it by.

Writes one line per task to bench/results.jsonl (or --results), evidence (with calls.jsonl and
breakdown.json) under output/bench-quick/ in the primary checkout, and a readable summary to
output/bench-quick/<run>/summary.md. Compare two runs with bench/quick/compare.py.
"""
import argparse
import hashlib
import datetime
import importlib.util
import json
import os
import re
import shutil
import statistics
import subprocess
import sys
import threading
import time
import urllib.request
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
TASKS_FILE = HERE / 'tasks.json'
MARKER = 'bench/run.py'   # other sessions' runners (bench/run.py ACTIVE_PATTERN) then see this run


def load(name, path):
    spec = importlib.util.spec_from_file_location(name, path)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


proxy = load('bench_quick_proxy', HERE / 'proxy.py')
breakdown = load('bench_quick_breakdown', HERE / 'breakdown.py')


# The engine -----------------------------------------------------------------------------------

def get_json(url, timeout=10):
    with urllib.request.urlopen(url, timeout=timeout) as response:
        return json.load(response)


def engine_identity(url, tag):
    """What the engine serves under `tag`: title, quantisation, file digest, context, slots; the
    fields it does not say are None (a model not loaded yet has no /api/ps row)."""
    ident = {'tag': tag, 'title': None, 'quant': None, 'digest': None, 'context': None, 'loaded': False, 'slots': None}
    try:
        tags = {row['name']: row for row in get_json(url + '/api/tags').get('models', [])}
        row = tags.get(tag) or {}
        ident['quant'] = (row.get('details') or {}).get('quantization_level') or None
        ident['digest'] = row.get('digest') or None
    except (OSError, ValueError):
        pass
    try:
        for row in get_json(url + '/api/ps').get('models', []):
            if row.get('name') == tag:
                ident.update({'loaded': True, 'digest': row.get('digest') or ident['digest'],
                              'quant': (row.get('details') or {}).get('quantization_level') or ident['quant'],
                              'context': row.get('context_length')})
    except (OSError, ValueError):
        pass
    try:
        ident['title'] = (get_json(url + '/earendel/reasoning').get('models', {}).get(tag) or {}).get('title')
    except (OSError, ValueError):
        pass
    try:
        ident['slots'] = get_json(url + '/earendel/slots').get('models', {}).get(tag)
    except (OSError, ValueError):
        pass
    return ident


def runner_identity(binary):
    """The job runner measured: its path and SHA-256. The line's `git` is this checkout's, which is
    not the runner's when EARENDEL_JOB_RUNNER points at another worktree's build (an A/B)."""
    binary = Path(binary)
    if not binary.is_file():
        return {'path': str(binary), 'sha256': None}
    return {'path': str(binary), 'sha256': hashlib.sha256(binary.read_bytes()).hexdigest()}


def model_name(ident):
    """«Inkling 2 Mini Q8_0»: the model and its quantisation, never the level alone."""
    parts = [ident.get('title') or ident['tag'], ident.get('quant')]
    return ' '.join(p for p in parts if p)


def env_switches(environ=None):
    """The EARENDEL_* switches this run was started with (an A/B arm's `EARENDEL_JOB_THINK_LEVEL=effort:low`),
    recorded in the line so each arm says what it changed; values that are paths are left out (they
    name folders on this Mac, not switches)."""
    environ = os.environ if environ is None else environ
    return {k: v for k, v in sorted(environ.items()) if k.startswith('EARENDEL_') and '/' not in v}


def evidence_root(bench, environ=None):
    """Where evidence and the jobs' projects go: `EARENDEL_BENCH_EVIDENCE_ROOT` when set (another disk,
    when this Mac's is full), else bench/run.py's primary checkout. bench/run.py's own lock stays where it
    is, so other benches still see this run."""
    environ = os.environ if environ is None else environ
    chosen = environ.get('EARENDEL_BENCH_EVIDENCE_ROOT')
    if chosen:
        bench.EVIDENCE_ROOT = Path(chosen).resolve()
        bench.EVIDENCE_ROOT.mkdir(parents=True, exist_ok=True)
    return bench.EVIDENCE_ROOT


def support_dir():
    return Path(os.environ.get('EARENDEL_SUPPORT_DIR') or Path.home() / 'Library' / 'Application Support' / 'Earendel')


ENGINE_LOG = support_dir() / 'engine' / 'llama-server.log'
DONE_LINE = re.compile(rb'print_timing: .*total time =')


def log_mark(path=ENGINE_LOG):
    """(inode, size) of the engine's log now; None when there is none."""
    try:
        stat = path.stat()
        return stat.st_ino, stat.st_size
    except OSError:
        return None


def completions_since(mark, path=ENGINE_LOG, backups=9):
    """Requests the engine finished since `mark` (its `print_timing … total time` lines), across the
    log's rotations (`.1` … newest first); None when the marked file rotated out of reach."""
    if mark is None:
        return None
    inode, offset = mark
    files = [path] + [path.with_name(f'{path.name}.{n}') for n in range(1, backups + 1)]
    count = 0
    for file in files:
        try:
            stat = file.stat()
            data = file.read_bytes()
        except OSError:
            continue
        if stat.st_ino == inode:
            return count + len(DONE_LINE.findall(data[offset:]))
        count += len(DONE_LINE.findall(data))
    return None


class Sampler:
    """Load average and swap every `period` seconds while a task runs."""

    def __init__(self, period=20.0):
        self.period, self.samples, self.stop_event = period, [], threading.Event()
        self.thread = threading.Thread(target=self.loop, daemon=True)

    @staticmethod
    def swap_gb():
        text = subprocess.run(['sysctl', '-n', 'vm.swapusage'], capture_output=True, text=True).stdout
        match = re.search(r'used = ([\d.]+)([MG])', text)
        if not match:
            return None
        value = float(match.group(1))
        return round(value / 1024 if match.group(2) == 'M' else value, 2)

    def sample(self):
        self.samples.append((time.time(), os.getloadavg()[0], self.swap_gb()))

    def loop(self):
        while not self.stop_event.is_set():
            self.sample()
            self.stop_event.wait(self.period)

    def start(self):
        self.thread.start()
        return self

    def stop(self):
        self.stop_event.set()
        self.thread.join(timeout=5)
        self.sample()
        loads = [s[1] for s in self.samples]
        swaps = [s[2] for s in self.samples if s[2] is not None]
        return {'load_max': round(max(loads), 1) if loads else None,
                'load_median': round(statistics.median(loads), 1) if loads else None,
                'swap_start_gb': swaps[0] if swaps else None,
                'swap_growth_gb': round(max(swaps) - swaps[0], 2) if swaps else None}


def foreign_runners(own=None):
    """Job runners or benches on this Mac that are not this run's."""
    own = own or os.getpid()
    rows = subprocess.run(['ps', '-axo', 'pid=,ppid=,command='], capture_output=True, text=True).stdout.splitlines()
    out = []
    for row in rows:
        pid, ppid, command = (row.strip().split(None, 2) + ['', '', ''])[:3]
        if not pid.isdigit() or int(pid) == own or int(ppid) == own:
            continue
        if ('earendel-job-runner' in command or re.search(r'bench/run\.py|bench/quick/run\.py|developer_evaluation', command)) \
                and 'grep' not in command:
            out.append(row.strip()[:200])
    return out


def disturbance(proxy_calls, engine_done, sampled, runners, ident_before, ident_after):
    """Why a run may not measure the model alone ([] = clean)."""
    reasons = []
    chats = len(breakdown.model_calls(proxy_calls))
    if engine_done is None:
        reasons.append('engine log rotated out of reach: other inference unknown')
    elif engine_done > chats:
        reasons.append(f'the engine finished {engine_done} requests, this job sent {chats}: other inference ran')
    if runners:
        reasons.append('another runner was active: ' + '; '.join(runners)[:300])
    if ident_before.get('digest') and ident_after.get('digest') and ident_before['digest'] != ident_after['digest']:
        reasons.append(f'the model changed during the run ({ident_before["digest"][:12]} -> {ident_after["digest"][:12]})')
    return reasons


# The run --------------------------------------------------------------------------------------

def read_jsonl(path):
    rows = []
    try:
        for text in Path(path).read_text().splitlines():
            try:
                rows.append(json.loads(text))
            except ValueError:
                continue
    except OSError:
        pass
    return rows


def journal_of(project):
    files = sorted((Path(project) / '.earendel' / 'journal').glob('*.jsonl'))
    return read_jsonl(files[-1]) if files else []


class QuickRun:
    """State of one invocation: the relay, and the per-task measures added to each result line."""

    def __init__(self, bench, *, run_id, label, tag, upstream, relay, out_root, settings, expect_quant=None):
        self.bench, self.run_id, self.label, self.tag, self.upstream = bench, run_id, label, tag, upstream
        self.relay, self.out_root, self.settings, self.expect_quant = relay, out_root, settings, expect_quant
        self.lines = []
        self.task = None

    def before(self, task):
        calls = self.out_root / self.run_id / f'{len(self.lines) + 1:02d}-{task["id"]}.calls.jsonl'
        calls.parent.mkdir(parents=True, exist_ok=True)
        self.relay.set_log(str(calls))
        self.task = {'calls': calls, 'mark': log_mark(), 'runners': foreign_runners(),
                     'ident': engine_identity(self.upstream, self.tag), 'sampler': Sampler().start(),
                     'started': time.time()}

    def enrich(self, line):
        """Add the breakdown and the disturbance checks to a result line, in place."""
        state, self.task = self.task, None
        if state is None:
            return line
        sampled = state['sampler'].stop()
        time.sleep(0.5)   # the relay writes a call's line when its connection closes
        self.relay.set_log(None)
        evidence = Path(line['evidence'])
        evidence = evidence if evidence.is_absolute() else self.bench.EVIDENCE_ROOT / evidence
        calls = read_jsonl(state['calls'])
        shutil.copy(state['calls'], evidence / 'calls.jsonl')
        journal = journal_of(evidence / 'project')
        try:
            transcript = json.loads((evidence / 'transcript.json').read_text())
        except (OSError, ValueError):
            transcript = []
        result = breakdown.breakdown(calls, journal, transcript)
        ident = engine_identity(self.upstream, self.tag)
        if not ident.get('loaded'):
            ident = {**state['ident'], **{k: v for k, v in ident.items() if v}}
        reasons = disturbance(calls, completions_since(state['mark']), sampled, state['runners'], state['ident'], ident)
        if self.expect_quant and ident.get('quant') and ident['quant'].lower() != self.expect_quant.lower():
            reasons.append(f'the engine served {ident["quant"]}, the run asked for {self.expect_quant}')
        quick = {'run_id': self.run_id, 'label': self.label, 'set': self.settings['set'], 'engine': ident,
                 'settings': self.settings, 'breakdown': result, 'sampled': sampled,
                 'engine_completions': completions_since(state['mark']), 'valid': not reasons, 'invalid_reasons': reasons,
                 'top_sinks': breakdown.top_sinks(result) if 'error' not in result else []}
        (evidence / 'breakdown.json').write_text(json.dumps(quick, indent=2, ensure_ascii=False))
        if reasons and line.get('outcome') in ('pass', 'fail'):
            quick['outcome_if_valid'] = line['outcome']
            line['outcome'] = 'invalid'
            line['notes'] = 'invalid: ' + '; '.join(reasons) + ' | ' + str(line.get('notes', ''))
        line['engine_tag'] = self.tag
        line['model'] = model_name(ident)
        line['quick'] = quick
        self.lines.append(line)
        return line


def install(bench, quick):
    original_run_task, original_append = bench.run_task, bench.append_result

    def run_task(task, **kwargs):
        quick.before(task)
        try:
            return original_run_task(task, **kwargs)
        finally:
            if quick.task is not None:   # the job ended without a result line
                quick.task['sampler'].stop()
                quick.task = None
                quick.relay.set_log(None)

    def append_result(path, line):
        quick.enrich(line)
        return original_append(path, line)

    bench.run_task, bench.append_result = run_task, append_result


# The summary ----------------------------------------------------------------------------------

def minutes(seconds):
    return '-' if seconds is None else f'{seconds / 60:.1f}'


def summary_rows(lines):
    rows = []
    for line in lines:
        q = line.get('quick') or {}
        b = q.get('breakdown') or {}
        actor = ((b.get('model') or {}).get('by_role') or {}).get('actor') or {}
        brief = ((b.get('model') or {}).get('by_role') or {}).get('brief') or {}
        rows.append({
            'task': line['task'], 'outcome': line['outcome'], 'wall_min': minutes(b.get('wall_s')),
            'brief_min': minutes((b.get('phases') or {}).get('before_first_actor_s')),
            'first_write_min': minutes(b.get('first_write_s')),
            'first_saved_edit_min': minutes((b.get('first_saved_edit') or {}).get('wall_s')),
            'turns': b.get('actor_turns'),
            'prefill_min': minutes((b.get('model') or {}).get('prefill_s')),
            'decode_min': minutes((b.get('model') or {}).get('decode_s')),
            'cache_hit': (b.get('cache') or {}).get('hit_rate'),
            'thinking_share': actor.get('thinking_share'), 'brief_thinking': brief.get('thinking_share'),
            'tools_min': minutes((b.get('tools') or {}).get('wall_s')),
            'refusals': (b.get('refusals') or {}).get('count'),
            'wasted_turns': (b.get('refusals') or {}).get('wasted_turns'),
            'top_sink': ', '.join(f'{k} {v / 60:.1f}m' for k, v in (q.get('top_sinks') or [])[:2]),
        })
    return rows


def aggregate_sinks(lines):
    """Seconds per named sink summed over the valid runs, largest first."""
    total = {}
    for line in lines:
        q = line.get('quick') or {}
        if not q.get('valid') or 'error' in (q.get('breakdown') or {}):
            continue
        for name, seconds in breakdown.top_sinks(q['breakdown'], n=99):
            total[name] = total.get(name, 0) + seconds
    return sorted(total.items(), key=lambda kv: -kv[1])


def render_summary(lines, header):
    rows = summary_rows(lines)
    cols = ['task', 'outcome', 'wall_min', 'brief_min', 'first_write_min', 'first_saved_edit_min', 'turns', 'prefill_min', 'decode_min',
            'cache_hit', 'thinking_share', 'tools_min', 'refusals', 'wasted_turns', 'top_sink']
    out = [header, '', '| ' + ' | '.join(cols) + ' |', '|' + '---|' * len(cols)]
    for row in rows:
        out.append('| ' + ' | '.join('-' if row[c] is None else str(row[c]) for c in cols) + ' |')
    valid = [l for l in lines if (l.get('quick') or {}).get('valid')]
    passed = sum(1 for l in valid if l['outcome'] == 'pass')
    walls = [l['quick']['breakdown']['wall_s'] for l in valid if 'wall_s' in l['quick']['breakdown']]
    out += ['', f'Valid runs {len(valid)}/{len(lines)}; L3 pass {passed}/{len(valid)}; '
                f'wall median {minutes(statistics.median(walls)) if walls else "-"} min, total {minutes(sum(walls))} min.']
    sinks = aggregate_sinks(lines)
    whole = sum(walls) or 1
    out += ['', 'Largest time sinks over the valid runs (seconds, share of all wall time):']
    out += [f'- {name}: {seconds:.0f} s ({100 * seconds / whole:.0f} %)' for name, seconds in sinks[:6]]
    invalid = [l for l in lines if not (l.get('quick') or {}).get('valid')]
    if invalid:
        out += ['', 'Invalid (rerun):'] + [f'- {l["task"]}: {"; ".join(l["quick"]["invalid_reasons"])}' for l in invalid]
    return '\n'.join(out) + '\n'


# Main -----------------------------------------------------------------------------------------

def task_ids(selector):
    if selector:
        return selector
    listed = json.loads(TASKS_FILE.read_text())
    return ','.join(t['id'] for t in listed['tasks'])


def parser():
    parser = argparse.ArgumentParser(description=__doc__.split('\n\n')[0])
    parser.add_argument('--model', required=True, help='the name the engine serves the model under, e.g. qwen3.6:35b-coding')
    parser.add_argument('--label', default=None, help='a short name for this run (default: model and date)')
    parser.add_argument('--tasks', default=None, help='comma-separated task ids (default: bench/quick/tasks.json)')
    parser.add_argument('--repeat', type=int, default=1, help='run the task list this many times')
    parser.add_argument('--expect-quant', default=None, help='refuse lines whose served quantisation differs (e.g. Q8_0)')
    parser.add_argument('--no-delegate', action='store_true', help='helpers off (the app turns them on by default)')
    parser.add_argument('--brief', action='store_true',
                        help='bring back the separate brief before the tool loop (off by default, like the app since 0.5.0)')
    parser.add_argument('--results', default=str(ROOT / 'bench' / 'results.jsonl'))
    parser.add_argument('--allow-dirty', action='store_true')
    parser.add_argument('--marker', default=None, help=argparse.SUPPRESS)
    return parser


def bench_arguments(args):
    """bench/run.py's arguments for this run. The brief is off unless --brief: the app's jobs skip it since
    0.5.0 (host developer_runtime/jobs.rs `brief_wanted`), while bench/run.py keeps it on by default."""
    out = ['--task', task_ids(args.tasks), '--model', args.model, '--offline']
    out += [] if args.no_delegate else ['--delegate']
    out += [] if args.brief else ['--no-brief']
    out += ['--allow-dirty'] if args.allow_dirty else []
    return out


def run_settings(args, binary=None):
    """The settings every result line of this run records."""
    tasks = json.loads(TASKS_FILE.read_text())
    return {'set': f'{tasks["set"]}-v{tasks["version"]}' if not args.tasks else 'custom',
            'delegate': not args.no_delegate, 'brief': bool(args.brief),
            'terminal': os.environ.get('EARENDEL_TERMINAL') or 'open (default)',
            'relay': True, 'repeat': args.repeat, 'runner': runner_identity(binary) if binary else None,
            'env': env_switches()}


def main(argv=None):
    argv = list(sys.argv[1:] if argv is None else argv)
    if '--marker' not in argv:
        # Other sessions' bench/run.py refuse to start while a process with that text runs.
        os.execv(sys.executable, [sys.executable, '-B', str(Path(__file__).resolve()), *argv, '--marker', MARKER])
    args = parser().parse_args(argv)

    run_rust = load('run_rust_for_quick', ROOT / 'tests' / 'rust_port' / 'bench' / 'run_rust.py')
    bench = run_rust.load_bench()
    upstream = bench.ollama_url()
    ident = engine_identity(upstream, args.model)
    if not ident.get('digest'):
        raise SystemExit(f'{args.model} is not served by the engine at {upstream}')
    relay = proxy.Relay(upstream, None).start()
    os.environ['OLLAMA_URL'] = f'http://127.0.0.1:{relay.port}'
    os.environ['EARENDEL_ENGINE_PORT'] = str(relay.port)

    binary = Path(os.environ.get('EARENDEL_JOB_RUNNER') or run_rust.DEFAULT_BINARY)
    if not args.allow_dirty and run_rust.dirty_rust():
        raise SystemExit('uncommitted changes in host/ or tests/rust_port/bench/: commit them or pass --allow-dirty')
    if not os.environ.get('EARENDEL_JOB_RUNNER'):
        run_rust.build()
    out_root = evidence_root(bench) / 'output' / 'bench-quick'
    stamp = datetime.datetime.now().strftime('%Y%m%dT%H%M')
    run_id = f'{stamp}-{args.label or re.sub(r"[^A-Za-z0-9.]+", "-", model_name(ident))}'
    settings = run_settings(args, binary)
    run_rust.install(bench, binary, results=Path(args.results), out_root=out_root)
    quick = QuickRun(bench, run_id=run_id, label=args.label, tag=args.model, upstream=upstream, relay=relay,
                     out_root=out_root, settings=settings, expect_quant=args.expect_quant)
    install(bench, quick)
    bench_args = bench_arguments(args)
    print(f'quick bench {run_id}: {model_name(ident)} via relay :{relay.port}', flush=True)
    try:
        for _ in range(max(1, args.repeat)):
            bench.main(bench_args)
    finally:
        relay.stop()
        text = render_summary(quick.lines, f'# Quick bench {run_id}\n\nModel {model_name(ident)} '
                                           f'(engine tag {args.model}, digest {str(ident.get("digest"))[:12]}), '
                                           f'helpers {"on" if settings["delegate"] else "off"}, '
                                           f'brief {"on" if settings["brief"] else "off"}, git {bench.git_state()[0]}.')
        path = out_root / run_id / 'summary.md'
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(text)
        print(text)
        print(f'summary: {path}')


if __name__ == '__main__':
    sys.exit(main())
