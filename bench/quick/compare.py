#!/usr/bin/env python3
"""Two quick-bench runs side by side (0.5.0).

    python3 bench/quick/compare.py A B [--results FILE ...]

--results takes one or more results files (default bench/results.jsonl): an A/B made in another
worktree names that worktree's file beside this one. A line found in two files counts once.

A and B are run ids or labels (`quick.run_id`, `quick.label` in the result lines); a label shared by
several runs takes all of them, so repeats compare as medians. Only valid lines count (a disturbed run
has outcome `invalid`). Per task: L3 passes as «x/k» (k = valid repeats), and the medians, with their
spread (min-max) when k > 1, of wall time, time before Arc's first turn (the brief), time to the first
file write, actor turns, prefill, decode and tool minutes, cache hit rate and refusals; then the
totals and the change B makes against A.

Then the paired comparison: only the tasks that both arms pass in at least one repeat, and in each
arm only its passing repeats, because the tokens and time of a failed job measure a different piece
of work. Per task and in total: the medians (and spread) of wall time, output tokens and thinking
tokens (the breakdown's estimate, `thinking_tokens_est` summed over the roles), and B's change
against A. A task with fewer than three valid repeats in an arm is marked: its median is not a
measure, only an indication.

Between the totals and the paired comparison, the cost per passed job: per task and arm, everything spent on all its valid repeats (failed ones
included) divided by its L3 passes, for wall time, output tokens and thinking tokens; a task with no
pass shows «no pass», never a number. Output tokens already include the thinking (the engine counts
them together), so the two are shown side by side and never added. The arm's total is the sum over the
tasks in both arms, no-pass tasks included, divided by all their passes; the paired comparison repeats
it over the paired tasks only. Its change B against A carries no noise estimate (a resample with no
pass has no cost), so it is marked «noise not estimated».

Every pass count and paired median prints the smallest difference this sample can separate, and marks a smaller one
«indistinguishable» (identical runs of a job vary more than many changes differ, so k = 3 sees only
large effects):
- pass counts: Fisher's exact test, two-sided, alpha 0.05, on the runs of each arm (repeats of
  different tasks counted as independent runs, an approximation); the threshold is the smallest
  difference in passed runs that would reach p < 0.05 from A's count;
- paired medians: a bootstrap (2000 resamples, seed 0) of each arm's passing repeats within each task;
  the threshold is the farther bound of the 95 % interval of B's change from the observed change, and a
  change smaller than it is indistinguishable. With one repeat in an arm there is no spread to resample:
  the threshold is not estimable and the change is indistinguishable.
"""
import argparse
import json
import math
import random
import statistics
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]

METRICS = [
    ('wall', lambda b: b.get('wall_s'), 'min'),
    ('brief', lambda b: (b.get('phases') or {}).get('before_first_actor_s'), 'min'),
    ('first write', lambda b: b.get('first_write_s'), 'min'),
    ('first saved edit', lambda b: (b.get('first_saved_edit') or {}).get('wall_s'), 'min'),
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


def numbers(values):
    return [v for v in values if isinstance(v, (int, float)) and not isinstance(v, bool)]


def median(values):
    values = numbers(values)
    return statistics.median(values) if values else None


def spread(values):
    """(min, max) of the numbers in `values`; None when there are none."""
    values = numbers(values)
    return (min(values), max(values)) if values else None


SMALL_K = 3   # under three repeats a median is an indication, not a measure
ALPHA = 0.05
RESAMPLES = 2000
SEED = 0


def fisher_p(passed_a, runs_a, passed_b, runs_b):
    """Fisher's exact test, two-sided: the probability of a pass split at least this uneven between the
    arms if both had the same pass rate (the sum of the hypergeometric tables no likelier than this one)."""
    total, passed = runs_a + runs_b, passed_a + passed_b
    whole = math.comb(total, runs_a)

    def prob(x):
        return math.comb(passed, x) * math.comb(total - passed, runs_a - x) / whole

    seen = prob(passed_a)
    low, high = max(0, passed - runs_b), min(passed, runs_a)
    return min(1.0, sum(prob(x) for x in range(low, high + 1) if prob(x) <= seen * (1 + 1e-9)))


def min_detectable_passes(passed_a, runs_a, runs_b):
    """The smallest difference in passed runs (B against A's rate) that reaches p < ALPHA; None when no
    split of these runs can (k = 3 of one task never does)."""
    base = round(passed_a * runs_b / runs_a) if runs_a else 0
    for d in range(1, runs_b + 1):
        for other in (base + d, base - d):
            if 0 <= other <= runs_b and fisher_p(passed_a, runs_a, other, runs_b) < ALPHA:
                return d
    return None


def pass_verdict(passed_a, runs_a, passed_b, runs_b):
    """One line: the pass counts, the threshold and whether the difference is distinguishable."""
    d = min_detectable_passes(passed_a, runs_a, runs_b)
    diff = passed_b - round(passed_a * runs_b / runs_a) if runs_a else passed_b
    reach = 'none at this k' if d is None else f'{d} runs ({100 * d / runs_b:.0f} pp)'
    p = fisher_p(passed_a, runs_a, passed_b, runs_b) if runs_a and runs_b else 1.0
    verdict = 'indistinguishable' if d is None or abs(diff) < d or p >= ALPHA else f'distinguishable (p = {p:.3f})'
    return (f'L3 pass A {passed_a}/{runs_a}, B {passed_b}/{runs_b}: difference {diff:+d} runs; detectable from '
            f'{reach} (Fisher exact, two-sided, alpha {ALPHA:g}): {verdict}').replace('difference +0', 'difference 0')


def bootstrap_change(pairs, rng):
    """B's change against A of the summed medians, recomputed on `pairs` [(values A, values B)] resampled
    within each arm; None when a sum of A is zero."""
    sa = sum(statistics.median(rng.choices(va, k=len(va))) for va, _ in pairs)
    sb = sum(statistics.median(rng.choices(vb, k=len(vb))) for _, vb in pairs)
    return (sb - sa) / sa if sa else None


def detectable_change(rows, metric, tasks=None):
    """(observed change, threshold) of a paired metric over `tasks` (default every paired row), both as
    fractions; threshold None when an arm has a single repeat of a task (no spread to resample)."""
    pairs = []
    for task, row in rows.items():
        if tasks is not None and task not in tasks:
            continue
        va, vb = (numbers(v) for v in row['values'][metric])
        if va and vb:
            pairs.append((va, vb))
    if not pairs:
        return None, None
    sa = sum(statistics.median(va) for va, _ in pairs)
    sb = sum(statistics.median(vb) for _, vb in pairs)
    change = (sb - sa) / sa if sa else None
    if change is None or any(len(va) < 2 or len(vb) < 2 for va, vb in pairs):
        return change, None
    rng = random.Random(SEED)
    draws = sorted(c for c in (bootstrap_change(pairs, rng) for _ in range(RESAMPLES)) if c is not None)
    low, high = draws[int(0.025 * len(draws))], draws[min(len(draws) - 1, int(0.975 * len(draws)))]
    return change, max(high - change, change - low)


def indistinguishable(change, threshold):
    return change is None or threshold is None or abs(change) < threshold


def change_verdict(change, threshold):
    """«-32 % (noise ±12 %: distinguishable)»."""
    if change is None:
        return '-'
    noise = 'noise not estimable at k=1' if threshold is None else f'noise ±{100 * threshold:.0f} %'
    return f'{100 * change:+.0f} % ({noise}: {"indistinguishable" if indistinguishable(change, threshold) else "distinguishable"})'


def thinking_tokens(b):
    """Thinking tokens of a job: the breakdown's per-role estimate summed (the engine counts only
    output tokens; breakdown.py splits them by the thinking share of the bytes)."""
    roles = (b.get('model') or {}).get('by_role') or {}
    values = numbers(row.get('thinking_tokens_est') for row in roles.values() if isinstance(row, dict))
    return sum(values) if values else None


PAIRED = [
    ('wall', lambda b: b.get('wall_s'), 'min'),
    ('output tokens', lambda b: (b.get('model') or {}).get('output_tokens'), 'n'),
    ('thinking tokens', thinking_tokens, 'n'),
]


def by_task(lines):
    out = {}
    for line in lines:
        if not line['quick'].get('valid'):
            continue
        out.setdefault(line['task'], []).append(line)
    return out


def task_stats(lines):
    stats = {'runs': len(lines), 'pass': sum(1 for l in lines if l['outcome'] == 'pass'), 'spread': {}}
    for name, get, _ in METRICS:
        values = [get(l['quick']['breakdown']) for l in lines]
        stats[name] = median(values)
        stats['spread'][name] = spread(values)
    return stats


def fmt(value, unit):
    if value is None:
        return '-'
    if unit == 'min':
        return f'{value / 60:.1f}'
    if unit == 'rate':
        return f'{100 * value:.0f}%'
    return f'{value:g}'


def fmt_spread(value, rng, unit, runs):
    """«4.1 (3.2-5.0)»: the median and, when more than one repeat counted, its min-max."""
    text = fmt(value, unit)
    if value is None or rng is None or runs < 2:
        return text
    return f'{text} ({fmt(rng[0], unit)}-{fmt(rng[1], unit)})'


def change(a, b):
    return f'{100 * (b - a) / a:+.0f} %' if a else '-'


def paired(a_lines, b_lines):
    """The paired comparison (module docstring): {task: row} for the tasks both arms pass at least
    once, the totals of their medians, and {task: why} for the tasks left out."""
    a, b = by_task(a_lines), by_task(b_lines)
    rows, left_out = {}, {}
    for task in sorted(set(a) | set(b)):
        if task not in a or task not in b:
            left_out[task] = f'only in {"A" if task in a else "B"}'
            continue
        pa = [l for l in a[task] if l['outcome'] == 'pass']
        pb = [l for l in b[task] if l['outcome'] == 'pass']
        if not pa or not pb:
            left_out[task] = 'no pass in ' + ' and '.join(n for n, p in (('A', pa), ('B', pb)) if not p)
            continue
        row = {'k': (len(a[task]), len(b[task])), 'pass': (len(pa), len(pb)), 'metrics': {}, 'values': {}}
        for name, get, _ in PAIRED:
            va = [get(l['quick']['breakdown']) for l in pa]
            vb = [get(l['quick']['breakdown']) for l in pb]
            row['values'][name] = (va, vb)
            row['metrics'][name] = ((median(va), spread(va), len(numbers(va))), (median(vb), spread(vb), len(numbers(vb))))
        rows[task] = row
    totals = {}
    for name, _, _ in PAIRED:
        both = [r['metrics'][name] for r in rows.values() if r['metrics'][name][0][0] is not None and r['metrics'][name][1][0] is not None]
        totals[name] = (sum(m[0][0] for m in both), sum(m[1][0] for m in both), len(both))
    return rows, totals, left_out


def cost(lines, get):
    """(total, passes) of a cost metric over the valid `lines`: `get` summed over every valid repeat, passed
    or not, and the L3 passes; total None when a repeat lacks the value (a partial sum would understate)."""
    valid = [l for l in lines if l['quick'].get('valid')]
    values = [get(l['quick']['breakdown']) for l in valid]
    total = sum(values) if valid and len(numbers(values)) == len(values) else None
    return total, sum(1 for l in valid if l['outcome'] == 'pass')


def fmt_cost(total, passes, unit):
    """The cost per passed job: «no pass» when nothing passed, «-» when it is unknown."""
    if not passes:
        return 'no pass'
    if total is None:
        return '-'
    return fmt(total / passes if unit == 'min' else round(total / passes), unit)


def cost_change(ca, cb, note=True):
    """B's change against A of a cost per pass, «-» when either is «no pass» or unknown."""
    (ta, pa), (tb, pb) = ca, cb
    if not pa or not pb or ta is None or tb is None or not ta:
        return '-'
    return change(ta / pa, tb / pb) + (' (noise not estimated)' if note else '')


def cost_totals(a_lines, b_lines, tasks):
    """{metric: (cost A, cost B)} over `tasks`: their spend summed, divided by their passes summed."""
    a = [l for l in a_lines if l['task'] in tasks]
    b = [l for l in b_lines if l['task'] in tasks]
    return {name: (cost(a, get), cost(b, get)) for name, get, _ in PAIRED}


def render_cost_totals(totals, what):
    out = []
    for name, _, unit in PAIRED:
        ca, cb = totals[name]
        text = lambda c: fmt_cost(*c, unit) + (' min' if unit == 'min' and c[1] and c[0] is not None else '')
        out.append(f'- {name} per pass over {what}: A {text(ca)}, B {text(cb)}, change {cost_change(ca, cb)} '
                   f'(L3 passes A {ca[1]}, B {cb[1]})')
    return out


def render_cost(a_lines, b_lines):
    a, b = by_task(a_lines), by_task(b_lines)
    small = set(small_samples(a_lines)) | set(small_samples(b_lines))
    out = ['## Cost per passed job', '',
           'Per task and arm: wall time (minutes), output tokens and thinking tokens spent on all valid repeats, '
           'failed ones included, divided by the L3 passes. Output tokens include the thinking (the engine counts '
           'them together); thinking is the breakdown\'s estimate, shown on its own, never added. «B vs A» has no '
           'noise estimate (a resample with no pass has no cost): read it as an indication.', '']
    head = ['task', 'L3 A', 'L3 B'] + [f'{n}/pass {arm}' for n, _, _ in PAIRED for arm in ('A', 'B', 'B vs A')]
    out += ['| ' + ' | '.join(head) + ' |', '|' + '---|' * len(head)]
    for task in sorted(set(a) | set(b)):
        la, lb = a.get(task, []), b.get(task, [])
        cells = [task + (' *' if task in small else ''),
                 f'{cost(la, lambda _: 0)[1]}/{len(la)}' if la else '-', f'{cost(lb, lambda _: 0)[1]}/{len(lb)}' if lb else '-']
        for name, get, unit in PAIRED:
            ca, cb = cost(la, get), cost(lb, get)
            cells += [fmt_cost(*ca, unit) if la else '-', fmt_cost(*cb, unit) if lb else '-',
                      cost_change(ca, cb, note=False) if la and lb else '-']
        out.append('| ' + ' | '.join(cells) + ' |')
    both = set(a) & set(b)
    out += [''] + (render_cost_totals(cost_totals(a_lines, b_lines, both), f'the {len(both)} tasks in both arms')
                   if both else ['- no task in both arms'])
    return out


def small_samples(lines):
    """{task: k} for the tasks with fewer than SMALL_K valid repeats."""
    return {t: len(ls) for t, ls in by_task(lines).items() if len(ls) < SMALL_K}


def levels(lines):
    """The reasoning levels the lines record (`reasoning.level`, `effort`), as one string."""
    seen = []
    for line in lines:
        r = line.get('reasoning') or {}
        text = r.get('level') if not r.get('effort') or r.get('effort') == r.get('level') else f'{r.get("level")} (effort {r["effort"]})'
        if text and text not in seen:
            seen.append(text)
    return ', '.join(seen) or '?'


def brief_state(lines):
    """Whether the lines' jobs ran the separate brief: the `brief` setting quick/run.py records since
    2026-12-09, else what the calls show (a `brief` role in the breakdown). Older lines differ: the
    2026-12-04 «inkling-q8» and «integ-050» runs had it, the 2026-12-05 Qwen4 runs did not."""
    seen = []
    for line in lines:
        quick = line.get('quick') or {}
        value = (quick.get('settings') or {}).get('brief')
        if value is None:
            roles = ((quick.get('breakdown') or {}).get('model') or {}).get('by_role') or {}
            text = 'on (brief calls recorded)' if (roles.get('brief') or {}).get('calls') else 'off (no brief call recorded)'
        else:
            text = 'on' if value else 'off'
        if text not in seen:
            seen.append(text)
    return ', '.join(seen) or '?'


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


def render_small(a_lines, b_lines):
    small_a, small_b = small_samples(a_lines), small_samples(b_lines)
    if not small_a and not small_b:
        return []
    out = [f'Small sample: fewer than {SMALL_K} valid repeats (marked *) in']
    for arm, small in (('A', small_a), ('B', small_b)):
        if small:
            out.append(f'- {arm}: ' + ', '.join(f'{t} k={k}' for t, k in sorted(small.items())))
    out.append('Their medians are an indication, not a measure: rerun with --repeat 3.')
    return out


def render_paired(a_lines, b_lines):
    rows, totals, left_out = paired(a_lines, b_lines)
    small = set(small_samples(a_lines)) | set(small_samples(b_lines))
    out = ['## Paired: tasks both arms pass', '',
           'Medians (min-max) over each arm\'s passing repeats only; wall in minutes, tokens as counted '
           '(thinking tokens are the breakdown\'s estimate). «B vs A» gives the change and the noise it must '
           'exceed (bootstrap, below).', '']
    head = ['task', 'L3 A', 'L3 B'] + [f'{n} {arm}' for n, _, _ in PAIRED for arm in ('A', 'B', 'B vs A')]
    out += ['| ' + ' | '.join(head) + ' |', '|' + '---|' * len(head)]
    for task, row in rows.items():
        (ka, kb), (pa, pb) = row['k'], row['pass']
        cells = [task + (' *' if task in small else ''), f'{pa}/{ka}', f'{pb}/{kb}']
        for name, _, unit in PAIRED:
            (ma, ra, na), (mb, rb, nb) = row['metrics'][name]
            cells += [fmt_spread(ma, ra, unit, na), fmt_spread(mb, rb, unit, nb),
                      change_verdict(*detectable_change(rows, name, {task}))]
        out.append('| ' + ' | '.join(cells) + ' |')
    out += ['', f'Paired tasks: {len(rows)}.']
    for name, _, unit in PAIRED:
        sa, sb, n = totals[name]
        suffix = ' min' if unit == 'min' else ''
        out.append(f'- {name} (sum of task medians over {n} tasks): A {fmt(sa, unit)}{suffix}, B {fmt(sb, unit)}{suffix}, '
                   f'change {change_verdict(*detectable_change(rows, name))}')
    out += ['', f'Noise: a bootstrap of each arm\'s passing repeats within each task ({RESAMPLES} resamples, seed {SEED}); '
                'a change smaller than the farther bound of its 95 % interval is indistinguishable from no change.']
    if rows:
        out += ['', 'Cost per passed job over the paired tasks (all their valid repeats, failed ones included, '
                    'divided by their L3 passes):']
        out += render_cost_totals(cost_totals(a_lines, b_lines, set(rows)), f'the {len(rows)} paired tasks')
    if left_out:
        out += ['', 'Left out of the pairing: ' + '; '.join(f'{t} ({why})' for t, why in left_out.items()) + '.']
    return out


def render(name_a, name_b, a_lines, b_lines):
    table, totals, both = compare(a_lines, b_lines)
    model = lambda lines: lines[0].get('model', '?')
    small = set(small_samples(a_lines)) | set(small_samples(b_lines))
    brief_a, brief_b = brief_state(a_lines), brief_state(b_lines)
    out = [f'A = {name_a} ({model(a_lines)}, reasoning {levels(a_lines)}, brief {brief_a}), '
           f'B = {name_b} ({model(b_lines)}, reasoning {levels(b_lines)}, brief {brief_b}); '
           'medians per task with their spread (min-max), minutes unless said.', '']
    if brief_a != brief_b:
        out += ['The arms differ in the brief (a separate model call before the tool loop): '
                'their times and tokens are not comparable on the reasoning level alone.', '']
    head = ['task', 'L3 A', 'L3 B'] + [f'{n} A/B' for n, _, _ in METRICS]
    out += ['| ' + ' | '.join(head) + ' |', '|' + '---|' * len(head)]
    for task, (sa, sb) in table.items():
        cells = [task + (' *' if task in small else ''),
                 f'{sa["pass"]}/{sa["runs"]}' if sa else '-', f'{sb["pass"]}/{sb["runs"]}' if sb else '-']
        for name, _, unit in METRICS:
            ca = fmt_spread(sa[name], sa['spread'][name], unit, sa['runs']) if sa else '-'
            cb = fmt_spread(sb[name], sb['spread'][name], unit, sb['runs']) if sb else '-'
            cells.append(f'{ca} / {cb}')
        out.append('| ' + ' | '.join(cells) + ' |')
    out += ['', f'Tasks in both: {len(both)}.',
            '- ' + pass_verdict(totals['pass'][0], totals['runs'][0], totals['pass'][1], totals['runs'][1]) if totals['runs'][0] and totals['runs'][1] else '- no task in both arms']
    reach = {t: min_detectable_passes(table[t][0]['pass'], table[t][0]['runs'], table[t][1]['runs']) for t in both}
    if both and all(d is None for d in reach.values()):
        out.append('- Per task, these repeats cannot separate any pass rate (Fisher exact): every per-task L3 difference is indistinguishable.')
    else:
        for t in both:
            sa, sb = table[t]
            if sa['pass'] * sb['runs'] != sb['pass'] * sa['runs']:
                out.append(f'- {t}: ' + pass_verdict(sa['pass'], sa['runs'], sb['pass'], sb['runs']))
    for name, unit in (('wall', 'min'), ('brief', 'min'), ('first write', 'min'), ('first saved edit', 'min'), ('prefill', 'min'), ('decode', 'min'), ('tools', 'min')):
        sa, sb = totals[name]
        out.append(f'- {name}: A {fmt(sa, unit)} min, B {fmt(sb, unit)} min ({change(sa, sb)})')
    small_text = render_small(a_lines, b_lines)
    out += [''] + small_text if small_text else []
    out += [''] + render_cost(a_lines, b_lines)
    out += [''] + render_paired(a_lines, b_lines)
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
