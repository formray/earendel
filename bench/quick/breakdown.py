"""Where a developer job's time went (0.5.0 quick bench): pure functions over what one run left.

Inputs, all already written by a bench run:
  calls       the measuring relay's lines (bench/quick/proxy.py): one per model request, with times
              and the engine's own counts
  journal     the job's action journal (`<project>/.earendel/journal/<job>.jsonl`): tool intents and
              results, commands, file writes, the job's start and end
  transcript  the job's messages (`transcript.json`): what each tool answered, so host refusals show

Definitions (bench/README.md, «Quick bench»):
  prompt_tokens   tokens the engine evaluated (`prompt_eval_count`); cached tokens are not in it
  cached_tokens   tokens it reused from the slot (`prompt_cached_count`); null when it did not say
  cache_hit_rate  cached / (cached + evaluated), over the calls that reported both
  prefill_s       the engine's own `prompt_eval_duration`; decode_s its `eval_duration`
  thinking share  thinking bytes / (thinking + answer + tool-call bytes); thinking *tokens* are an
                  estimate (output tokens × that share), the engine counts only their sum
  roles           a call offering tools whose first message is the job's own is an `actor` turn,
                  one with another first message a `helper` (subagent); a structured call (format)
                  before the first actor turn is `brief`, after the last `after_finish` (acceptance,
                  review), between them `side`; anything else `other`
  refusal         a tool answer `{"ok": false, "reason": ...}` with no exit code: the host refused
                  the call; a turn whose every call was refused is a wasted turn
  accounting      wall = model ∪ tools ∪ unaccounted (unions of intervals, so parallel helpers do not
                  count twice); `unaccounted_s` is host time outside both
"""
import datetime
import json
from collections import Counter, defaultdict

ROLES = ('brief', 'actor', 'helper', 'side', 'after_finish', 'other')
WRITE_TOOLS = ('write_file', 'apply_edit', 'notebook_edit')


def epoch(stamp):
    """ISO-8601 UTC (`2026-12-03T21:20:06.410Z`) as epoch seconds."""
    return datetime.datetime.fromisoformat(stamp.replace('Z', '+00:00')).timestamp()


def union(intervals):
    """Total seconds covered by (start, end) intervals, overlaps counted once."""
    total, current = 0.0, None
    for start, end in sorted((s, e) for s, e in intervals if s is not None and e is not None and e > s):
        if current is None or start > current[1]:
            if current:
                total += current[1] - current[0]
            current = [start, end]
        else:
            current[1] = max(current[1], end)
    if current:
        total += current[1] - current[0]
    return total


def model_calls(calls):
    """The relay lines that were model turns (POST /api/chat or /v1/... with an answer)."""
    return [c for c in calls if c.get('method') == 'POST' and str(c.get('path', '')).split('?')[0] in
            ('/api/chat', '/api/generate', '/v1/chat/completions', '/v1/responses')]


def classify(calls):
    """{seq: role} for model calls (definitions in the module docstring)."""
    chats = model_calls(calls)
    tool_calls = [c for c in chats if c.get('tools')]
    systems = Counter(c.get('system_sha') for c in tool_calls)
    actor_sha = systems.most_common(1)[0][0] if systems else None
    actors = [c for c in tool_calls if c.get('system_sha') == actor_sha]
    first = min((c['t_open'] for c in actors), default=None)
    last = max((c['t_open'] for c in actors), default=None)
    roles = {}
    for c in chats:
        if c.get('tools'):
            roles[c['seq']] = 'actor' if c.get('system_sha') == actor_sha else 'helper'
        elif c.get('format_keys') is not None:
            if first is None or c['t_open'] < first:
                roles[c['seq']] = 'brief'
            elif c['t_open'] > last:
                roles[c['seq']] = 'after_finish'
            else:
                roles[c['seq']] = 'side'
        else:
            roles[c['seq']] = 'other'
    return roles


def _num(value):
    return value if isinstance(value, (int, float)) and not isinstance(value, bool) else None


def role_totals(chats, roles):
    """Per role: calls, wall, prefill and decode tokens and seconds, cache, output bytes."""
    out = {}
    for role in ROLES:
        rows = [c for c in chats if roles.get(c['seq']) == role]
        if not rows:
            continue
        evaluated = sum(_num(c.get('prompt_eval_count')) or 0 for c in rows)
        cached_rows = [c for c in rows if _num(c.get('prompt_cached_count')) is not None]
        prefill = sum(_num(c.get('prompt_eval_s')) or 0 for c in rows)
        output = sum(_num(c.get('eval_count')) or 0 for c in rows)
        decode = sum(_num(c.get('eval_s')) or 0 for c in rows)
        thinking = sum(c.get('thinking_bytes') or 0 for c in rows)
        answer = sum((c.get('content_bytes') or 0) + (c.get('tool_call_bytes') or 0) for c in rows)
        share = thinking / (thinking + answer) if thinking + answer else 0.0
        out[role] = {
            'calls': len(rows),
            'wall_s': round(union((c['t_open'], c['t_close']) for c in rows), 1),
            'prompt_tokens': evaluated,
            'cached_tokens': sum(c['prompt_cached_count'] for c in cached_rows) if cached_rows else None,
            'prefill_s': round(prefill, 1),
            'prefill_tok_s': round(evaluated / prefill, 1) if prefill else None,
            'output_tokens': output,
            'decode_s': round(decode, 1),
            'decode_tok_s': round(output / decode, 1) if decode else None,
            'thinking_bytes': thinking,
            'answer_bytes': answer,
            'thinking_share': round(share, 3),
            'thinking_tokens_est': round(output * share),
            # Seconds a call was open beyond the engine's prefill and decode: the host's preflight,
            # queueing behind another request, template work, the relay.
            'overhead_s': round(sum(max(0.0, c['t_close'] - c['t_open'] - (_num(c.get('prompt_eval_s')) or 0)
                                        - (_num(c.get('eval_s')) or 0)) for c in rows), 1),
        }
    return out


def cache(chats, roles):
    """Compare adjacent actor calls. A gap bounds possible repeated work. Inputs may change."""
    def counts(c):
        return all(_num(c.get(k)) is not None and c[k] >= 0 for k in ('prompt_cached_count', 'prompt_eval_count'))

    reported = [c for c in chats if counts(c)]
    cached = sum(c['prompt_cached_count'] for c in reported)
    evaluated = sum(c['prompt_eval_count'] for c in reported)
    actors = sorted((c for c in chats if roles.get(c['seq']) == 'actor'), key=lambda c: c['t_open'])
    misses, miss_s = 0, 0.0
    largest = None
    for previous, current in zip(actors, actors[1:]):
        if not (counts(previous) and counts(current)):
            continue
        # Keep the historical prompt-only threshold, without bridging unreported calls.
        before = previous['prompt_eval_count'] + previous['prompt_cached_count']
        if before and current['prompt_cached_count'] < 0.5 * before:
            misses += 1
            miss_s += _num(current.get('prompt_eval_s')) or 0
        # A long answer may be evaluated again even when its entire prompt was reused.
        # Compare only the overlap in lengths. Prefill time covers ALL evaluated tokens.
        output = _num(previous.get('eval_count'))
        if output is None or output < 0:
            continue
        reused, fresh = current['prompt_cached_count'], current['prompt_eval_count']
        gap = min(before + output, reused + fresh) - reused
        if gap > (largest['gap'] if largest else 0):
            largest = {'previous_seq': previous['seq'], 'seq': current['seq'],
                       'previous_input': before, 'previous_output': output, 'cached': reused,
                       'evaluated': fresh, 'gap': gap, 'prefill_s': _num(current.get('prompt_eval_s'))}
    return {'reported_calls': len(reported), 'unreported_calls': len(chats) - len(reported),
            'cached_tokens': cached, 'evaluated_tokens': evaluated,
            'hit_rate': round(cached / (cached + evaluated), 3) if cached + evaluated else None,
            'actor_misses': misses, 'actor_miss_prefill_s': round(miss_s, 1), 'largest_actor_gap': largest}


def journal_tools(journal):
    """Tool calls from intent/result pairs: per tool count and seconds, and their intervals."""
    intents = {r['call_id']: r for r in journal if r.get('kind') == 'intent' and r.get('call_id')}
    per, intervals = defaultdict(lambda: {'calls': 0, 'seconds': 0.0, 'failed': 0}), []
    for r in journal:
        if r.get('kind') != 'result' or r.get('call_id') not in intents:
            continue
        intent = intents[r['call_id']]
        start, end = epoch(intent['t']), epoch(r['t'])
        row = per[intent.get('tool')]
        row['calls'] += 1
        row['seconds'] += max(0.0, end - start)
        row['failed'] += 0 if r.get('ok') else 1
        intervals.append((start, end))
    return {name: {**row, 'seconds': round(row['seconds'], 1)} for name, row in sorted(per.items())}, intervals


def first_write(journal, start):
    """Seconds to the first edit intent, including refusals. Kept for historical comparisons."""
    times = [epoch(r['t']) for r in journal if r.get('kind') == 'intent' and r.get('tool') in WRITE_TOOLS]
    return round(min(times) - start, 1) if times else None


def first_saved_edit(journal, start):
    """Time to a recorded create/modify from an edit tool, with completed actor work up to that point."""
    tools, actors = {}, []
    for row in journal:
        kind, call = row.get('kind'), row.get('call_id')
        if kind == 'intent' and call:
            tools[call] = row.get('tool')
        elif kind == 'model' and row.get('role') == 'actor':
            actors.append(row)
        elif kind == 'file' and row.get('op') in ('create', 'modify') and tools.get(call) in WRITE_TOOLS:
            def total(key):
                counts = [_num(r.get(key)) for r in actors]
                if not counts or any(n is None or n < 0 for n in counts):
                    return None
                return round(sum(counts), 2)

            return {'wall_s': round(epoch(row['t']) - start, 2), 'tool': tools[call],
                    'actor_calls': len(actors), 'prefill_s': total('prompt_s'),
                    'decode_s': total('output_s'), 'output_tokens': total('output_tokens')}
    return None


def refusals(transcript):
    """Host refusals in the tool answers, by reason, and the turns where every call was refused."""
    reasons, wasted, turn = Counter(), 0, []

    def close(turn):
        return 1 if turn and all(turn) else 0

    for message in transcript or []:
        role = message.get('role') if isinstance(message, dict) else None
        if role == 'assistant':
            wasted += close(turn)
            turn = []
        elif role == 'tool':
            try:
                answer = json.loads(message.get('content') or '')
            except (TypeError, ValueError):
                answer = None
            refused = isinstance(answer, dict) and answer.get('ok') is False and 'exit_code' not in answer \
                and isinstance(answer.get('reason'), str)
            if refused:
                reasons[answer['reason']] += 1
            turn.append(refused)
    wasted += close(turn)
    return {'count': sum(reasons.values()), 'by_reason': dict(reasons.most_common()), 'wasted_turns': wasted}


def breakdown(calls, journal, transcript, started=None, ended=None):
    """The time breakdown of one job (see the module docstring); `started`/`ended` epoch seconds
    override the journal's job_start / end."""
    chats = model_calls(calls)
    roles = classify(calls)
    starts = [epoch(r['t']) for r in journal if r.get('kind') == 'job_start']
    ends = [epoch(r['t']) for r in journal if r.get('kind') == 'end']
    started = started or (starts[0] if starts else min((c['t_open'] for c in chats), default=None))
    ended = ended or (ends[-1] if ends else max((c['t_close'] for c in chats), default=None))
    if started is None or ended is None:
        return {'error': 'no job start or end: neither a journal nor model calls'}
    wall = ended - started
    model_intervals = [(c['t_open'], c['t_close']) for c in chats]
    tools, tool_intervals = journal_tools(journal)
    actor_open = sorted(c['t_open'] for c in chats if roles.get(c['seq']) == 'actor')
    actor_close = max((c['t_close'] for c in chats if roles.get(c['seq']) == 'actor'), default=None)
    model_s, tools_s = union(model_intervals), union(tool_intervals)
    covered = union(model_intervals + tool_intervals)
    by_role = role_totals(chats, roles)
    output = sum(_num(c.get('eval_count')) or 0 for c in chats)
    return {
        'wall_s': round(wall, 1),
        'phases': {
            'before_first_actor_s': round(actor_open[0] - started, 1) if actor_open else None,
            'actor_loop_s': round(actor_close - actor_open[0], 1) if actor_open else None,
            'after_last_actor_s': round(ended - actor_close, 1) if actor_close else None,
        },
        'first_write_s': first_write(journal, started),
        'first_saved_edit': first_saved_edit(journal, started),
        'model': {
            'calls': len(chats), 'wall_s': round(model_s, 1),
            'prefill_s': round(sum(_num(c.get('prompt_eval_s')) or 0 for c in chats), 1),
            'decode_s': round(sum(_num(c.get('eval_s')) or 0 for c in chats), 1),
            'output_tokens': output,
            'errors': sum(1 for c in chats if (c.get('status') or 0) >= 400 or c.get('relay_error')),
            'by_role': by_role,
        },
        'cache': cache(chats, roles),
        'tools': {'wall_s': round(tools_s, 1), 'by_tool': tools},
        'refusals': refusals(transcript),
        'unaccounted_s': round(max(0.0, wall - covered), 1),
        'actor_turns': len(actor_open),
    }


def top_sinks(result, n=3):
    """The `n` largest named time sinks of a breakdown, largest first: (name, seconds)."""
    sinks = {}
    for role, row in (result.get('model') or {}).get('by_role', {}).items():
        sinks[f'{role} prefill'] = row['prefill_s']
        thinking = row['decode_s'] * row['thinking_share']
        sinks[f'{role} thinking (est.)'] = round(thinking, 1)
        sinks[f'{role} answer'] = round(row['decode_s'] - thinking, 1)
        sinks[f'{role} call overhead'] = row.get('overhead_s', 0)
    sinks['tools'] = (result.get('tools') or {}).get('wall_s', 0)
    sinks['unaccounted'] = result.get('unaccounted_s', 0)
    return sorted(((k, v) for k, v in sinks.items() if v), key=lambda kv: -kv[1])[:n]
