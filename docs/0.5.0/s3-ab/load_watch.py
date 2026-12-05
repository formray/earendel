#!/usr/bin/env python3
"""The Mac's load during an S3 window, once a minute, and which jobs it disturbed.

    python3 -B docs/0.5.0/s3-ab/load_watch.py log OUT.jsonl        # until OUT.jsonl.stop exists
    python3 -B docs/0.5.0/s3-ab/load_watch.py mark OUT.jsonl LABEL [LABEL ...] [--run-id-from STAMP] [--write]

Each minute: the 1-minute load, the CPU of the measured work (job runners and everything they start,
the bench, the engine and its llama-servers) and the CPU of everything else («foreign»), with the
three busiest foreign processes.

The rule (coordinator, 2026-12-04): a job run while the load is above 8 is disturbed and not counted.
The job's own builds and tests raise the load too (the baseline's hexdump reached 169 on its own
cargo build), so a minute is disturbed only when the load is above 8 *and* the foreign CPU is at
least 350% (first 200%; the Mac's own background measured ≈250% median before the 2026-12-05 run, so
200% sat at idle). The report also counts the jobs dropped at 200% and by the literal load-above-8 rule. `mark` prints every job of the given labels with its worst minute; with --write it
records in each row of bench/results.jsonl its load window (quick.load_window: start, end, mean, disturbed, the reason with the worst minute's
foreign top 3 in invalid_reasons). It also counts the jobs the literal rule (load above 8 alone) would drop.
"""
import json
import os
import subprocess
import sys
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parents[3]
LOAD_LIMIT = 8.0
FOREIGN_CPU_LIMIT = 350.0   # percent (coordinator 2026-12-05: the idle background measured ≈250%, median)
OTHER_LIMITS = (200.0,)    # also counted in the report, so the choice can be re-judged
MEASURED = ('earendel-job-runner', 'bench/run.py', 'quick_shim.py', 'bench/quick/run.py',
            'earendel-engine serve', 'llama-server', 'load_watch.py')


def processes():
    rows = subprocess.run(['ps', '-axo', 'pid=,ppid=,pcpu=,command='], capture_output=True, text=True).stdout
    out = {}
    for row in rows.splitlines():
        parts = row.strip().split(None, 3)
        if len(parts) == 4 and parts[0].isdigit() and parts[1].isdigit():
            try:
                out[int(parts[0])] = (int(parts[1]), float(parts[2]), parts[3])
            except ValueError:
                continue
    return out


def measured_pids(procs):
    """Roots matching MEASURED and all their descendants."""
    children = {}
    for pid, (ppid, _, _) in procs.items():
        children.setdefault(ppid, []).append(pid)
    todo = [pid for pid, (_, _, cmd) in procs.items() if any(m in cmd for m in MEASURED)]
    seen = set()
    while todo:
        pid = todo.pop()
        if pid not in seen:
            seen.add(pid)
            todo.extend(children.get(pid, []))
    return seen


def sample():
    procs = processes()
    own = measured_pids(procs)
    own_cpu = sum(procs[p][1] for p in own)
    foreign = sorted(((cpu, cmd) for pid, (_, cpu, cmd) in procs.items() if pid not in own), reverse=True)
    return {'t': round(time.time(), 1), 'load1': round(os.getloadavg()[0], 2),
            'own_cpu': round(own_cpu, 1), 'foreign_cpu': round(sum(c for c, _ in foreign), 1),
            'top_foreign': [f'{c:.0f}% {cmd[:90]}' for c, cmd in foreign[:3]]}


def log(out):
    out = Path(out)
    stop = Path(str(out) + '.stop')
    while not stop.exists():
        with out.open('a') as f:
            f.write(json.dumps(sample()) + '\n')
        for _ in range(60):
            if stop.exists():
                break
            time.sleep(1)


def disturbed(minute, limit=None):
    return minute['load1'] > LOAD_LIMIT and minute['foreign_cpu'] >= (FOREIGN_CPU_LIMIT if limit is None else limit)


def last_close(evidence):
    calls = ROOT / evidence / 'calls.jsonl'
    closes = []
    try:
        for text in calls.read_text().splitlines():
            try:
                closes.append(float(json.loads(text).get('t_close') or 0))
            except ValueError:
                continue
    except OSError:
        return None
    return max(closes) if closes else None


def load_window(inside):
    """Load and foreign CPU at the job's first and last minute, and the mean over the job."""
    if not inside:
        return {}
    mean = lambda key: round(sum(m[key] for m in inside) / len(inside), 1)
    return {'start': {'load1': inside[0]['load1'], 'foreign_cpu': inside[0]['foreign_cpu']},
            'end': {'load1': inside[-1]['load1'], 'foreign_cpu': inside[-1]['foreign_cpu']},
            'mean': {'load1': mean('load1'), 'foreign_cpu': mean('foreign_cpu')}, 'samples': len(inside)}


def describe(window):
    if not window:
        return ''
    s, e, m = window['start'], window['end'], window['mean']
    return (f'load {s["load1"]}->{e["load1"]} (mean {m["load1"]}), '
            f'foreign {s["foreign_cpu"]:.0f}->{e["foreign_cpu"]:.0f}% (mean {m["foreign_cpu"]:.0f}%)')


def mark(log_path, labels, run_id_from='', write=False):
    minutes = sorted((json.loads(t) for path in str(log_path).split(',') for t in Path(path).read_text().splitlines()
                      if t.strip()), key=lambda m: m['t'])
    results = ROOT / 'bench' / 'results.jsonl'
    lines = results.read_text().splitlines()
    changed = literal = judged = primary = 0
    other = {limit: 0 for limit in OTHER_LIMITS}
    for i, text in enumerate(lines):
        try:
            row = json.loads(text)
        except ValueError:
            continue
        quick = row.get('quick') or {}
        if quick.get('label') not in labels or str(quick.get('run_id', '')) < run_id_from:
            continue
        end = last_close(row.get('evidence', ''))
        if end is None or not row.get('minutes'):
            print(f'{quick["label"]} {row["task"]}: no evidence times, not judged')
            continue
        start = end - float(row['minutes']) * 60
        inside = [m for m in minutes if start <= m['t'] <= end]
        bad = [m for m in inside if disturbed(m)]
        judged += 1
        primary += bool(bad)
        literal += any(m['load1'] > LOAD_LIMIT for m in inside)
        for limit in OTHER_LIMITS:
            other[limit] += any(disturbed(m, limit) for m in inside)
        worst = max(inside, key=lambda m: (disturbed(m), m['foreign_cpu']), default=None)
        verdict = f'DISTURBED ({len(bad)} min)' if bad else ('clean' if inside else 'no load samples')
        window = load_window(inside)
        print(f'{quick["label"]:15} {row["task"]:28} {row.get("outcome"):8} {row["minutes"]:6} min  '
              f'{len(inside)} samples  {verdict}  ' + describe(window)
              + (f'  worst: load {worst["load1"]}, foreign {worst["foreign_cpu"]}% {worst["top_foreign"][:1]}' if bad else ''))
        reason = (f'load above {LOAD_LIMIT:g} with {FOREIGN_CPU_LIMIT:g}% foreign CPU for {len(bad)} of '
                  f'{len(inside)} minutes (S3 window rule); worst minute: load {worst["load1"]}, foreign '
                  f'{worst["foreign_cpu"]}%: ' + '; '.join(worst['top_foreign'])) if bad else ''
        if write and inside:
            # Giuseppe, 2026-12-05: start without waiting for the Mac to settle; no job is held or repeated
            # for load. The row keeps its validity and carries the background it ran under.
            quick['load_window'] = dict(window, disturbed=bool(bad), reason=reason)
            row['quick'] = quick
            lines[i] = json.dumps(row, ensure_ascii=False)
            changed += 1
    if write and changed:
        results.write_text('\n'.join(lines) + '\n')
    print(f'jobs judged: {judged}; disturbed at load above {LOAD_LIMIT:g} with foreign >= {FOREIGN_CPU_LIMIT:g}%: {primary}; '
          + '; '.join(f'at >= {limit:g}%: {n}' for limit, n in other.items())
          + f'; literal rule (load above {LOAD_LIMIT:g} alone): {literal}')
    foreign = sorted(m['foreign_cpu'] for m in minutes)
    if foreign:
        print(f'foreign CPU over the whole log: median {foreign[len(foreign) // 2]:g}%, {len(foreign)} minutes')
    print(f'{changed} rows given their load window' if write else '(dry: --write records each row\'s load window)')


def main(argv):
    if len(argv) >= 2 and argv[0] == 'log':
        log(argv[1])
    elif len(argv) >= 3 and argv[0] == 'mark':
        args = argv[1:]
        write = '--write' in args
        args = [a for a in args if a != '--write']
        run_id_from = ''
        if '--run-id-from' in args:
            k = args.index('--run-id-from')
            run_id_from = args[k + 1]
            del args[k:k + 2]
        mark(args[0], set(args[1:]), run_id_from, write)
    else:
        print(__doc__)
        return 2
    return 0


if __name__ == '__main__':
    sys.exit(main(sys.argv[1:]))
