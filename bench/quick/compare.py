#!/usr/bin/env python3
"""Two quick-bench runs side by side (0.5.0).

    python3 bench/quick/compare.py A B [--results FILE ...]

--results takes one or more results files (default bench/results.jsonl): an A/B made in another
worktree names that worktree's file beside this one. A line found in two files counts once.

A and B are run ids or labels (`quick.run_id`, `quick.label` in the result lines); a label shared by
several runs takes all of them, so repeats compare as medians. Only valid lines count (a disturbed run
has outcome `invalid`). Per task: L3 verdicts, and the medians of wall time, time before Arc's first
turn (the brief), time to the first file write, actor turns, prefill and decode minutes, cache hit
rate and thinking share; then the totals and the change B makes against A.
"""
import argparse
import json
import statistics
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]

METRICS = [
    ('wall', lambda b: b.get('wall_s'), 'min'),
    ('brief', lambda b: (b.get('phases') or {}).get('before_first_actor_s'), 'min'),
    ('first write', lambda b: b.get('first_write_s'), 'min'),
    ('turns', lambda b: b.get('actor_turns'), 'n'),
    ('prefill', lambda b: (b.get('model') or {}).get('prefill_s'), 'min'),
    ('decode', lambda b: (b.get('model') or {}).get('decode_s'), 'min'),
    ('tools', lambda b: (b.get('tools') or {}).get('wall_s'), 'min'),
    ('cache hit', lambda b: (b.get('cache') or {}).get('hit_rate'), 'rate'),
    ('refusals', lambda b: (b.get('refusals') or {}).get('count'), 'n'),
]


def read(paths):
    rows, seen = [], set()
    for path in [paths] if isinstance(paths, (str, Path)) else paths:
        for text in Path(path).read_text().splitlines():
            try:
                row = json.loads(text)
            except ValueError:
                continue
            if isinstance(row.get('quick'), dict):
                key = json.dumps(row, sort_keys=True)
                if key not in seen:
                    seen.add(key)
                    rows.append(row)
    return rows


def select(rows, name):
    chosen = [r for r in rows if name in (r['quick'].get('run_id'), r['quick'].get('label'))]
    if not chosen:
        raise SystemExit(f'no quick-bench lines for {name!r}')
    return chosen


def median(values):
    values = [v for v in values if isinstance(v, (int, float))]
    return statistics.median(values) if values else None


def by_task(lines):
    out = {}
    for line in lines:
        if not line['quick'].get('valid'):
            continue
        out.setdefault(line['task'], []).append(line)
    return out


def task_stats(lines):
    stats = {'runs': len(lines), 'pass': sum(1 for l in lines if l['outcome'] == 'pass')}
    for name, get, _ in METRICS:
        stats[name] = median(get(l['quick']['breakdown']) for l in lines)
    return stats


def fmt(value, unit):
    if value is None:
        return '-'
    if unit == 'min':
        return f'{value / 60:.1f}'
    if unit == 'rate':
        return f'{100 * value:.0f}%'
    return f'{value:g}'


def compare(a_lines, b_lines):
    """{task: (stats A, stats B)} over the tasks either run has, and the totals."""
    a, b = by_task(a_lines), by_task(b_lines)
    tasks = sorted(set(a) | set(b))
    table = {t: (task_stats(a[t]) if t in a else None, task_stats(b[t]) if t in b else None) for t in tasks}
    both = [t for t in tasks if t in a and t in b]
    totals = {}
    for name, _, unit in METRICS:
        if unit == 'rate':
            continue
        sa = sum(table[t][0][name] or 0 for t in both)
        sb = sum(table[t][1][name] or 0 for t in both)
        totals[name] = (sa, sb)
    totals['pass'] = (sum(table[t][0]['pass'] for t in both), sum(table[t][1]['pass'] for t in both))
    totals['runs'] = (sum(table[t][0]['runs'] for t in both), sum(table[t][1]['runs'] for t in both))
    return table, totals, both


def render(name_a, name_b, a_lines, b_lines):
    table, totals, both = compare(a_lines, b_lines)
    model = lambda lines: lines[0].get('model', '?')
    out = [f'A = {name_a} ({model(a_lines)}), B = {name_b} ({model(b_lines)}); medians per task, minutes unless said.', '']
    head = ['task', 'pass A/B'] + [f'{n} A/B' for n, _, _ in METRICS]
    out += ['| ' + ' | '.join(head) + ' |', '|' + '---|' * len(head)]
    for task, (sa, sb) in table.items():
        cells = [task, f'{sa["pass"] if sa else "-"}/{sa["runs"] if sa else "-"} · {sb["pass"] if sb else "-"}/{sb["runs"] if sb else "-"}']
        for name, _, unit in METRICS:
            cells.append(f'{fmt(sa[name], unit) if sa else "-"} / {fmt(sb[name], unit) if sb else "-"}')
        out.append('| ' + ' | '.join(cells) + ' |')
    out += ['', f'Tasks in both: {len(both)}. L3 pass A {totals["pass"][0]}/{totals["runs"][0]}, B {totals["pass"][1]}/{totals["runs"][1]}.']
    for name, unit in (('wall', 'min'), ('brief', 'min'), ('first write', 'min'), ('prefill', 'min'), ('decode', 'min'), ('tools', 'min')):
        sa, sb = totals[name]
        change = f'{100 * (sb - sa) / sa:+.0f} %' if sa else '-'
        out.append(f'- {name}: A {fmt(sa, unit)} min, B {fmt(sb, unit)} min ({change})')
    return '\n'.join(out) + '\n'


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__.split('\n\n')[0])
    parser.add_argument('a')
    parser.add_argument('b')
    parser.add_argument('--results', nargs='+', default=[str(ROOT / 'bench' / 'results.jsonl')])
    args = parser.parse_args(argv)
    rows = read(args.results)
    print(render(args.a, args.b, select(rows, args.a), select(rows, args.b)))


if __name__ == '__main__':
    main()
