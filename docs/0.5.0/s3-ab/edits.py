#!/usr/bin/env python3
"""Per job of one quick-bench run: whether the arm's switches took, and what apply_edit did.

    python3 docs/0.5.0/s3-ab/edits.py LABEL [--results bench/results.jsonl] [--root DIR]

Switch check, from the job's own evidence: the actions bound the system message states («Make at most
N tool calls»), the minutes before the actor's first turn (the brief; near 0 without it), and whether
list_files was among the tools offered in the first actor request (absent with the small toolset).

The tolerant edit has no switch: it acts only after the exact match failed. So its effect is counted,
not A/B'd: the apply_edit calls that landed exactly, landed through the tolerant match (`matched` in
the result), and failed (with their reason).

--root is where the lines' `evidence` paths start (ab.sh keeps evidence in this worktree).
"""
import argparse
import collections
import json
import re
from pathlib import Path

ROOT = Path(__file__).resolve().parents[3]


def edits(transcript):
    count = collections.Counter()
    reasons = collections.Counter()
    for message in transcript:
        if message.get('role') != 'tool' or message.get('tool_name') != 'apply_edit':
            continue
        try:
            result = json.loads(message.get('content') or '{}')
        except ValueError:
            count['unreadable'] += 1
            continue
        if result.get('ok') and result.get('matched'):
            count['tolerant'] += 1
        elif result.get('ok'):
            count['exact'] += 1
        else:
            count['failed'] += 1
            reasons[str(result.get('reason') or result.get('error') or 'unknown')] += 1
    return count, reasons


def bound(transcript):
    system = next((m.get('content') or '' for m in transcript if m.get('role') == 'system'), '')
    found = re.search(r'Make at most (\d+) tool calls', re.sub(r'\s+', ' ', system))
    return int(found.group(1)) if found else None


def first_tools(calls_path):
    if not calls_path.exists():
        return None
    for text in calls_path.read_text().splitlines():
        try:
            call = json.loads(text)
        except ValueError:
            continue
        tools = call.get('tools')
        if isinstance(tools, str):
            try:
                tools = json.loads(tools.replace("'", '"'))
            except ValueError:
                tools = [tools]
        if tools:
            return [str(t) for t in tools]
    return None


def main(argv=None):
    parser = argparse.ArgumentParser()
    parser.add_argument('label')
    parser.add_argument('--results', default=str(ROOT / 'bench' / 'results.jsonl'))
    parser.add_argument('--root', default=str(ROOT))
    args = parser.parse_args(argv)
    base = Path(args.root)
    total = collections.Counter()
    for text in Path(args.results).read_text().splitlines():
        try:
            line = json.loads(text)
        except ValueError:
            continue
        quick = line.get('quick') or {}
        if args.label not in (quick.get('label'), quick.get('run_id')):
            continue
        folder = Path(line['evidence']) if Path(line['evidence']).is_absolute() else base / line['evidence']
        transcript_path = folder / 'transcript.json'
        if not transcript_path.exists():
            print(f"{line['task']} ({line['outcome']}): no transcript at {folder}")
            continue
        transcript = json.loads(transcript_path.read_text())
        count, reasons = edits(transcript)
        total.update(count)
        phases = (quick.get('breakdown') or {}).get('phases') or {}
        before = phases.get('before_first_actor_s')
        tools = first_tools(folder / 'calls.jsonl')
        offered = '?' if tools is None else ('yes' if any('list_files' in t for t in tools) else 'no')
        print(f"{line['task']} ({line['outcome']}, valid {quick.get('valid')}): bound {bound(transcript)}, "
              f"before first actor turn {'-' if before is None else f'{before / 60:.1f} min'}, "
              f"list_files offered {offered}; apply_edit exact {count['exact']}, tolerant {count['tolerant']}, "
              f"failed {count['failed']} {dict(reasons) if reasons else ''}")
    print(f"all: apply_edit exact {total['exact']}, tolerant {total['tolerant']}, failed {total['failed']}")


if __name__ == '__main__':
    main()
