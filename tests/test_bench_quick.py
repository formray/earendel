"""0.5.0 quick bench: the measuring relay (bench/quick/proxy.py) and the time breakdown
(bench/quick/breakdown.py)."""
import importlib.util
import json
import socket
import tempfile
import threading
import time
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]


def load(name, path):
    spec = importlib.util.spec_from_file_location(name, path)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


proxy = load('bench_quick_proxy', ROOT / 'bench' / 'quick' / 'proxy.py')
breakdown = load('bench_quick_breakdown', ROOT / 'bench' / 'quick' / 'breakdown.py')
compare = load('bench_quick_compare', ROOT / 'bench' / 'quick' / 'compare.py')
quick_run = load('bench_quick_run', ROOT / 'bench' / 'quick' / 'run.py')


def chunk(data):
    return f'{len(data):x}\r\n'.encode() + data + b'\r\n'


def frames():
    rows = [
        {'message': {'role': 'assistant', 'content': '', 'thinking': 'Let me think'}, 'done': False},
        {'message': {'role': 'assistant', 'content': 'Hello'}, 'done': False},
        {'message': {'role': 'assistant', 'content': '', 'tool_calls': [{'function': {'name': 'write_file', 'arguments': {'path': 'a.py', 'content': 'x = 1\n'}}}]}, 'done': False},
        {'message': {'role': 'assistant', 'content': ''}, 'done': True, 'done_reason': 'stop', 'prompt_eval_count': 120,
         'prompt_cached_count': 880, 'prompt_eval_duration': 600_000_000, 'eval_count': 40, 'eval_duration': 2_000_000_000,
         'total_duration': 2_700_000_000},
    ]
    return [(json.dumps(r) + '\n').encode() for r in rows]


class FakeEngine:
    """One-connection-at-a-time HTTP server answering /api/chat with chunked NDJSON, a pause between frames."""

    def __init__(self, pause=0.05):
        self.server = socket.create_server(('127.0.0.1', 0))
        self.port = self.server.getsockname()[1]
        self.pause = pause
        self.requests = []
        threading.Thread(target=self.serve, daemon=True).start()

    def serve(self):
        while True:
            try:
                conn, _ = self.server.accept()
            except OSError:
                return
            data = b''
            while b'\r\n\r\n' not in data:
                data += conn.recv(65536)
            head, _, body = data.partition(b'\r\n\r\n')
            length = int([l for l in head.decode().split('\r\n') if l.lower().startswith('content-length')][0].split(':')[1])
            while len(body) < length:
                body += conn.recv(65536)
            self.requests.append(head + b'\r\n\r\n' + body)
            conn.sendall(b'HTTP/1.1 200 OK\r\nContent-Type: application/x-ndjson\r\nTransfer-Encoding: chunked\r\n\r\n')
            for frame in frames():
                time.sleep(self.pause)
                conn.sendall(chunk(frame))
            conn.sendall(b'0\r\n\r\n')
            conn.close()

    def close(self):
        self.server.close()


def post(port, body):
    raw = json.dumps(body).encode()
    sock = socket.create_connection(('127.0.0.1', port))
    sock.sendall(f'POST /api/chat HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nContent-Type: application/json\r\n'
                 f'Content-Length: {len(raw)}\r\nConnection: close\r\n\r\n'.encode() + raw)
    out = b''
    while data := sock.recv(65536):
        out += data
    sock.close()
    return out


class Relay(unittest.TestCase):
    def test_bytes_pass_unchanged_and_the_call_is_recorded_with_its_times_and_counts(self):
        engine = FakeEngine()
        with tempfile.TemporaryDirectory() as tmp:
            log = Path(tmp) / 'calls.jsonl'
            relay = proxy.Relay(f'http://127.0.0.1:{engine.port}', str(log)).start()
            body = {'model': 'qwen3.6:35b-coding', 'messages': [{'role': 'system', 'content': 'You are Arc.'}, {'role': 'user', 'content': 'hi'}],
                    'tools': [{'type': 'function', 'function': {'name': 'write_file'}}], 'think': True, 'options': {'num_ctx': 262144}}
            through = post(relay.port, body)
            direct = post(engine.port, body)
            for _ in range(50):
                if log.exists() and log.read_text().strip():
                    break
                time.sleep(0.05)
            relay.stop()
            engine.close()
            self.assertEqual(through, direct, 'the relay must not change a byte')
            strip_host = lambda raw: b'\r\n'.join(l for l in raw.split(b'\r\n') if not l.startswith(b'Host:'))
            self.assertEqual(strip_host(engine.requests[0]), strip_host(engine.requests[1]), 'nor of the request')
            row = json.loads(log.read_text().splitlines()[0])
        self.assertEqual((row['method'], row['path'], row['status'], row['model']), ('POST', '/api/chat', 200, 'qwen3.6:35b-coding'))
        self.assertEqual(row['tools'], ['write_file'])
        self.assertEqual(row['num_ctx'], 262144)
        self.assertEqual((row['prompt_eval_count'], row['prompt_cached_count'], row['eval_count']), (120, 880, 40))
        self.assertEqual((row['prompt_eval_s'], row['eval_s']), (0.6, 2.0))
        self.assertEqual(row['thinking_bytes'], len('Let me think'))
        self.assertEqual(row['content_bytes'], len('Hello'))
        self.assertGreater(row['tool_call_bytes'], 0)
        self.assertEqual(row['tool_calls'], ['write_file'])
        # Frames arrive 50 ms apart: thinking first, then words, then the tool call, then the close.
        self.assertLess(row['t_open'], row['t_first_thinking'])
        self.assertLess(row['t_first_thinking'], row['t_first_content'])
        self.assertLess(row['t_first_content'], row['t_first_tool_call'])
        self.assertLessEqual(row['t_first_tool_call'], row['t_close'])
        self.assertNotIn('messages_text', row)

    def test_dechunk_keeps_offsets_and_a_torn_chunk(self):
        body = chunk(b'{"a":1}\n') + chunk(b'{"b":') + b'5\r\n2}\n'
        segments = proxy.dechunk(body)
        self.assertEqual(b''.join(p for p, _ in segments), b'{"a":1}\n{"b":2}\n')
        frames_ = proxy.frames_with_offsets(segments)
        self.assertEqual([f for f, _ in frames_], [b'{"a":1}', b'{"b":2}'])
        self.assertLess(frames_[0][1], frames_[1][1])


    def test_the_direct_wire_s_sse_answer_gives_the_same_counts_as_an_ollama_frame(self):
        def data(v):
            return b'data: ' + json.dumps(v).encode() + b'\n\n'
        def delta(d):
            return data({'choices': [{'index': 0, 'delta': d, 'finish_reason': None}]})
        body = (b': earendel\n\n' + delta({'role': 'assistant', 'content': None})
                + delta({'reasoning_content': 'Look.'}) + delta({'content': 'Writing.'})
                + delta({'tool_calls': [{'index': 0, 'id': 'c0', 'type': 'function', 'function': {'name': 'write_file'}}]})
                + delta({'tool_calls': [{'index': 0, 'function': {'arguments': '{"path": "a'}}]})
                + delta({'tool_calls': [{'index': 0, 'function': {'arguments': '.rs"}'}}]})
                + data({'choices': [{'index': 0, 'delta': {}, 'finish_reason': 'tool_calls'}]})
                + data({'choices': [], 'usage': {'prompt_tokens': 7000}, 'timings': {'prompt_n': 300, 'cache_n': 6700,
                        'prompt_ms': 1860.0, 'predicted_n': 200, 'predicted_ms': 8200.0}})
                + data({'model': 'm', 'choices': [], 'earendel': {'done_reason': 'stop', 'total_duration': 12_000_000_000,
                        'reasoning': {'level': 'none'}}})
                + b'data: [DONE]\n\n')
        raw = b'HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\n\r\n' + body
        out = proxy.describe_response(raw, [(len(raw), 1.0)])
        self.assertEqual((out['thinking_bytes'], out['content_bytes'], out['tool_call_bytes']), (5, 8, 16))
        self.assertEqual(out['tool_calls'], ['write_file'])
        self.assertEqual((out['prompt_eval_count'], out['prompt_cached_count'], out['eval_count']), (300, 6700, 200))
        self.assertEqual((out['prompt_eval_s'], out['eval_s'], out['total_s']), (1.86, 8.2, 12.0))
        self.assertEqual((out['done_reason'], out['reasoning']), ('stop', {'level': 'none'}))
        self.assertEqual(out['t_first_tool_call'], 1.0)

    def test_the_direct_wire_s_request_names_its_context_and_output_cap(self):
        body = json.dumps({'model': 'm', 'messages': [{'role': 'system', 'content': 's'}], 'max_tokens': 4096,
                           'num_ctx': 262144, 'think': False}).encode()
        raw = b'POST /v1/chat/completions HTTP/1.1\r\ncontent-length: %d\r\n\r\n' % len(body) + body
        out = proxy.describe_request(raw)
        self.assertEqual((out['path'], out['num_ctx'], out['num_predict']), ('/v1/chat/completions', 262144, 4096))


def iso(t):
    import datetime
    return datetime.datetime.fromtimestamp(t, datetime.timezone.utc).isoformat(timespec='milliseconds').replace('+00:00', 'Z')


T0 = 1_800_000_000.0


def call(seq, t_open, t_close, *, tools=None, fmt=None, system='actor', prompt=100, cached=None, prefill=1.0,
         out=50, decode=2.0, thinking=0, content=10, tool_bytes=0):
    return {'seq': seq, 'method': 'POST', 'path': '/api/chat', 'status': 200, 't_open': T0 + t_open, 't_close': T0 + t_close,
            'tools': tools or [], 'format_keys': fmt, 'system_sha': system, 'prompt_eval_count': prompt,
            'prompt_cached_count': cached, 'prompt_eval_s': prefill, 'eval_count': out, 'eval_s': decode,
            'thinking_bytes': thinking, 'content_bytes': content, 'tool_call_bytes': tool_bytes}


def job_journal():
    rows = [{'kind': 'job_start', 't': iso(T0)}]
    rows += [{'kind': 'intent', 't': iso(T0 + 130), 'call_id': '1.1', 'tool': 'read_file'},
             {'kind': 'result', 't': iso(T0 + 130.5), 'call_id': '1.1', 'ok': True},
             {'kind': 'intent', 't': iso(T0 + 200), 'call_id': '2.1', 'tool': 'write_file'},
             {'kind': 'result', 't': iso(T0 + 201), 'call_id': '2.1', 'ok': True},
             {'kind': 'intent', 't': iso(T0 + 260), 'call_id': '3.1', 'tool': 'run_command'},
             {'kind': 'result', 't': iso(T0 + 290), 'call_id': '3.1', 'ok': False},
             {'kind': 'end', 't': iso(T0 + 400)}]
    return rows


def job_calls():
    return [
        call(1, 0, 100, fmt=['goal', 'requirements'], system='brief', prompt=2000, cached=0, prefill=10, out=800, decode=80, thinking=3000, content=1000),
        call(2, 100, 130, tools=['read_file'], prompt=8000, cached=0, prefill=25, out=40, decode=4, tool_bytes=20),
        call(3, 131, 200, tools=['write_file'], prompt=300, cached=8040, prefill=2, out=1200, decode=60, thinking=1000, tool_bytes=3000),
        call(4, 201, 260, tools=['run_command'], prompt=9000, cached=100, prefill=45, out=50, decode=5, tool_bytes=40),
        # A helper's turn overlapping the actor's: counted once in the model's wall time.
        call(5, 210, 250, tools=['read_file'], system='helper', prompt=500, cached=0, prefill=3, out=30, decode=3),
        call(6, 291, 330, tools=['finish'], prompt=200, cached=9100, prefill=1, out=20, decode=2),
        call(7, 340, 390, fmt=['verdict'], system='review', prompt=4000, cached=0, prefill=20, out=300, decode=25),
    ]


class Breakdown(unittest.TestCase):
    def test_first_saved_edit_needs_a_recorded_change_and_counts_only_completed_actor_turns(self):
        def at(second, kind, **fields):
            return dict(t=iso(T0 + second), kind=kind, **fields)

        rows = [at(0, 'job_start'), at(2, 'model', role='helper', prompt_s=2, output_s=1, output_tokens=7),
                at(3, 'intent', call_id='1.1', tool='write_file'), at(4, 'result', call_id='1.1', ok=False),
                at(5, 'intent', call_id='1.2', tool='run_command'), at(6, 'file', call_id='1.2', op='create'),
                at(12, 'model', role='actor', prompt_s=2.1, output_s=5, output_tokens=72),
                at(13, 'intent', call_id='2.1', tool='apply_edit'), at(14, 'file', call_id='2.1', op='delete'),
                at(15, 'file', call_id='2.1', op='modify'), at(16, 'result', call_id='2.1', ok=True),
                at(20, 'model', role='actor', prompt_s=1, output_s=3, output_tokens=40), at(21, 'end')]
        timing = breakdown.breakdown([], rows, [])
        self.assertEqual(timing['first_write_s'], 3)
        self.assertEqual(timing['first_saved_edit'], dict(wall_s=15, tool='apply_edit', actor_calls=1,
                                                         prefill_s=2.1, decode_s=5, output_tokens=72))
        self.assertIsNone(breakdown.breakdown([], rows[:9] + rows[-1:], [])['first_saved_edit'])
        rows[6].pop('output_s')
        self.assertIsNone(breakdown.breakdown([], rows, [])['first_saved_edit']['decode_s'])

    def test_expensive_transition_can_reuse_almost_all_of_the_previous_prompt(self):
        # A long generation can dwarf the prompt. The old prompt-only metric sees no miss.
        rows = [
            dict(seq=1, t_open=0, prompt_cached_count=18603, prompt_eval_count=392, eval_count=24085),
            dict(seq=2, t_open=620, prompt_cached_count=18991, prompt_eval_count=24637, prompt_eval_s=72.86, eval_count=768),
            dict(seq=3, t_open=710, prompt_cached_count=44395, prompt_eval_count=459, prompt_eval_s=1.44),
        ]
        result = breakdown.cache(rows, {1: 'actor', 2: 'actor', 3: 'actor'})
        self.assertEqual(result['actor_misses'], 0)
        self.assertEqual(result['largest_actor_gap'], {
            'previous_seq': 1, 'seq': 2, 'previous_input': 18995, 'previous_output': 24085,
            'cached': 18991, 'evaluated': 24637, 'gap': 24089, 'prefill_s': 72.86})

    def test_shorter_context_and_missing_counts_do_not_invent_cache_gaps(self):
        rows = [
            dict(seq=1, t_open=0, prompt_cached_count=0, prompt_eval_count=50, eval_count=300),
            dict(seq=2, t_open=1, prompt_cached_count=40, prompt_eval_count=0, eval_count=20),
            dict(seq=3, t_open=2, prompt_cached_count=None, prompt_eval_count=300, eval_count=400),
            dict(seq=4, t_open=3, prompt_cached_count=1, prompt_eval_count=650, eval_count=None),
            dict(seq=5, t_open=4, prompt_cached_count=600, prompt_eval_count=600, eval_count=2),
        ]
        result = breakdown.cache(rows, {r['seq']: 'actor' for r in rows})
        self.assertIsNone(result['largest_actor_gap'])
        self.assertEqual(result['actor_misses'], 0)

    def test_roles_phases_cache_and_accounting_of_a_job(self):
        transcript = [{'role': 'assistant'}, {'role': 'tool', 'content': '{"ok": true}'},
                      {'role': 'assistant'}, {'role': 'tool', 'content': '{"ok": false, "reason": "repeated_call"}'},
                      {'role': 'assistant'}, {'role': 'tool', 'content': '{"ok": false, "exit_code": 1}'}]
        result = breakdown.breakdown(job_calls(), job_journal(), transcript)
        self.assertEqual(result['wall_s'], 400.0)
        roles = result['model']['by_role']
        self.assertEqual({k: v['calls'] for k, v in roles.items()}, {'brief': 1, 'actor': 4, 'helper': 1, 'after_finish': 1})
        self.assertEqual(result['phases'], {'before_first_actor_s': 100.0, 'actor_loop_s': 230.0, 'after_last_actor_s': 70.0})
        self.assertEqual(result['first_write_s'], 200.0)
        self.assertEqual(result['actor_turns'], 4)
        # Turn 4 re-read 9000 tokens although turn 3 left 8340 in the slot: one miss, 45 s of prefill.
        self.assertEqual((result['cache']['actor_misses'], result['cache']['actor_miss_prefill_s']), (1, 45.0))
        self.assertEqual(result['cache']['cached_tokens'], 8040 + 100 + 9100)
        self.assertAlmostEqual(result['cache']['hit_rate'], 17240 / (17240 + 24000), places=3)
        self.assertEqual(roles['actor']['prefill_tok_s'], round(17500 / 73, 1))
        self.assertEqual(roles['brief']['thinking_share'], 0.75)
        self.assertEqual(roles['brief']['thinking_tokens_est'], 600)
        # Model ∪ tools covers 0-100, 100-200, 200-201 (write), 201-260, 260-290 (command), 291-330, 340-390.
        self.assertEqual(result['model']['wall_s'], 100 + 30 + 69 + 59 + 39 + 50)
        self.assertEqual(result['tools']['wall_s'], 31.5)
        self.assertEqual(result['unaccounted_s'], 400 - (100 + 30 + 0.5 + 69 + 1 + 59 + 30 + 39 + 50))
        self.assertEqual(result['tools']['by_tool']['run_command'], {'calls': 1, 'seconds': 30.0, 'failed': 1})
        self.assertEqual(result['refusals'], {'count': 1, 'by_reason': {'repeated_call': 1}, 'wasted_turns': 1})
        self.assertEqual(breakdown.top_sinks(result)[0], ('actor prefill', 73.0))

    def test_a_failed_command_is_not_a_refusal_and_a_mixed_turn_is_not_wasted(self):
        transcript = [{'role': 'assistant'}, {'role': 'tool', 'content': '{"ok": false, "reason": "restricted_file"}'},
                      {'role': 'tool', 'content': '{"ok": true}'},
                      {'role': 'assistant'}, {'role': 'tool', 'content': '{"ok": false, "exit_code": 2, "host_note": "x", "reason": "y"}'}]
        self.assertEqual(breakdown.refusals(transcript), {'count': 1, 'by_reason': {'restricted_file': 1}, 'wasted_turns': 0})

    def test_without_cache_reports_the_rate_is_unknown_not_zero(self):
        calls = [call(1, 0, 10, tools=['x'], cached=None), call(2, 11, 20, tools=['x'], cached=None)]
        result = breakdown.breakdown(calls, [], [])
        self.assertIsNone(result['cache']['hit_rate'])
        self.assertEqual(result['cache']['unreported_calls'], 2)
        self.assertIsNone(result['first_write_s'])

    def test_union_counts_overlaps_once(self):
        self.assertEqual(breakdown.union([(0, 10), (5, 15), (20, 25), (None, 3)]), 20)


class EngineLog(unittest.TestCase):
    def test_requests_are_counted_across_a_rotation(self):
        done = b'[1] 1.2.3 I slot print_timing: id  0 | task 7 |       total time =     266.81 ms /    12 tokens\n'
        other = b'[1] 1.2.3 I slot      release: id  0 | task 7 | stop processing\n'
        with tempfile.TemporaryDirectory() as tmp:
            log = Path(tmp) / 'llama-server.log'
            log.write_bytes(done + other)
            mark = quick_run.log_mark(log)
            with open(log, 'ab') as handle:
                handle.write(done)
            log.rename(log.with_name('llama-server.log.1'))
            log.write_bytes(done + other + done)
            self.assertEqual(quick_run.completions_since(mark, log), 3)
            self.assertIsNone(quick_run.completions_since((mark[0] + 99999, 0), log), 'a mark rotated away is unknown')

    def test_more_engine_requests_than_the_job_sent_make_the_run_invalid(self):
        calls = [call(1, 0, 10, tools=['x']), call(2, 11, 20, tools=['x'])]
        same = {'digest': 'abc'}
        self.assertEqual(quick_run.disturbance(calls, 2, {}, [], same, same), [])
        self.assertIn('other inference ran', quick_run.disturbance(calls, 3, {}, [], same, same)[0])
        self.assertIn('model changed', quick_run.disturbance(calls, 2, {}, [], same, {'digest': 'def'})[0])
        self.assertIn('unknown', quick_run.disturbance(calls, None, {}, [], same, same)[0])

    def test_the_line_names_the_runner_it_measured(self):
        import hashlib, tempfile
        with tempfile.TemporaryDirectory() as tmp:
            binary = Path(tmp) / 'earendel-job-runner'
            binary.write_bytes(b'runner')
            self.assertEqual(quick_run.runner_identity(binary), {'path': str(binary), 'sha256': hashlib.sha256(b'runner').hexdigest()})
            self.assertIsNone(quick_run.runner_identity(Path(tmp) / 'missing')['sha256'])

    def test_evidence_can_go_to_another_disk(self):
        import types
        with tempfile.TemporaryDirectory() as tmp:
            bench = types.SimpleNamespace(EVIDENCE_ROOT=Path('/primary'))
            self.assertEqual(quick_run.evidence_root(bench, {}), Path('/primary'))
            other = Path(tmp) / 'ssd' / 'bench-k3'
            self.assertEqual(quick_run.evidence_root(bench, {'EARENDEL_BENCH_EVIDENCE_ROOT': str(other)}), other.resolve())
            self.assertEqual(bench.EVIDENCE_ROOT, other.resolve())
            self.assertTrue(other.is_dir())

    def test_the_line_records_the_arm_switches_but_no_paths(self):
        env = {'EARENDEL_JOB_THINK_LEVEL': 'effort:low', 'EARENDEL_JOB_RUNNER': '/a/b/earendel-job-runner', 'HOME': '/x', 'EARENDEL_BRIEF': '0'}
        self.assertEqual(quick_run.env_switches(env), {'EARENDEL_BRIEF': '0', 'EARENDEL_JOB_THINK_LEVEL': 'effort:low'})

    def test_jobs_run_without_the_brief_like_the_app(self):
        # The app's jobs skip the separate brief since 0.5.0 (developer_runtime/jobs.rs brief_wanted);
        # bench/run.py keeps it on unless told --no-brief, so the quick bench must pass it.
        args = quick_run.parser().parse_args(['--model', 'm'])
        self.assertFalse(args.brief)
        self.assertIn('--no-brief', quick_run.bench_arguments(args))
        self.assertFalse(quick_run.run_settings(args)['brief'])
        on = quick_run.parser().parse_args(['--model', 'm', '--brief'])
        self.assertNotIn('--no-brief', quick_run.bench_arguments(on))
        self.assertTrue(quick_run.run_settings(on)['brief'])

    def test_the_line_names_the_model_and_its_quantisation(self):
        self.assertEqual(quick_run.model_name({'tag': 'qwen3.6:35b-coding', 'title': 'Inkling 2 Mini', 'quant': 'Q8_0'}), 'Inkling 2 Mini Q8_0')
        self.assertEqual(quick_run.model_name({'tag': 'qwen3.6:35b-coding', 'title': None, 'quant': None}), 'qwen3.6:35b-coding')


class Compare(unittest.TestCase):
    def line(self, run, task, outcome, wall, valid=True):
        result = breakdown.breakdown(job_calls(), job_journal(), [])
        result['wall_s'] = wall
        return {'task': task, 'outcome': outcome, 'model': run, 'quick': {'run_id': run, 'label': run, 'valid': valid, 'breakdown': result}}

    def test_medians_per_task_and_invalid_lines_left_out(self):
        a = [self.line('q8', 't1', 'pass', 600), self.line('q8', 't1', 'pass', 1200), self.line('q8', 't2', 'fail', 300)]
        b = [self.line('q4', 't1', 'pass', 300), self.line('q4', 't2', 'invalid', 10, valid=False)]
        table, totals, both = compare.compare(a, b)
        self.assertEqual(table['t1'][0]['wall'], 900)
        self.assertIsNone(table['t2'][1])
        self.assertEqual(both, ['t1'])
        self.assertEqual(totals['wall'], (900, 300))
        text = compare.render('q8', 'q4', a, b)
        self.assertIn('wall: A 15.0 min, B 5.0 min (-67 %)', text)

    def test_reads_runs_from_several_results_files(self):
        # An A/B from another worktree: its lines live in that worktree's results.jsonl.
        import json, tempfile
        with tempfile.TemporaryDirectory() as tmp:
            one, two = Path(tmp) / 'a.jsonl', Path(tmp) / 'b.jsonl'
            one.write_text(json.dumps(self.line('q8', 't1', 'pass', 600)) + '\nnot json\n')
            two.write_text(json.dumps(self.line('ab', 't1', 'pass', 300)) + '\n')
            rows = compare.read([one, two])
            self.assertEqual([r['quick']['run_id'] for r in rows], ['q8', 'ab'])
            self.assertEqual(len(compare.read([one, one])), 1)


class Paired(unittest.TestCase):
    """The paired comparison, x/k and spread on lines recorded by a real quick-bench run: Qwen4-35B-A3B
    Q8 at its default level and at «low», one repeat each of three tasks (bench/results.jsonl,
    2026-12-05)."""

    FIXTURE = ROOT / 'tests' / 'fixtures' / 'bench_quick_qwen4_levels.jsonl'

    def recorded(self):
        rows = compare.read(self.FIXTURE)
        return compare.select(rows, 'qwen4-q8-default'), compare.select(rows, 'qwen4-q8-low')

    def repeat(self, line, outcome=None, wall=None, output=None):
        """Another repeat of a recorded line, with a different outcome, wall time or output tokens."""
        copy = json.loads(json.dumps(line))
        if outcome:
            copy['outcome'] = outcome
        b = copy['quick']['breakdown']
        if wall is not None:
            b['wall_s'] = wall
        if output is not None:
            b['model']['output_tokens'] = output
        return copy

    def test_the_header_says_whether_the_brief_ran(self):
        # The 2026-12-05 lines carry no `brief` setting and no brief call: they ran without it.
        high, low = self.recorded()
        self.assertEqual(compare.brief_state(high), 'off (no brief call recorded)')
        on = [self.repeat(line) for line in low]
        for line in on:
            line['quick']['breakdown']['model']['by_role']['brief'] = {'calls': 2}
        self.assertEqual(compare.brief_state(on), 'on (brief calls recorded)')
        chosen = [self.repeat(line) for line in low]
        chosen[0]['quick']['settings']['brief'] = False
        self.assertEqual(compare.brief_state(chosen[:1]), 'off')
        text = compare.render('old', 'new', on, high)
        self.assertIn('brief on (brief calls recorded)', text)
        self.assertIn('The arms differ in the brief', text)
        self.assertNotIn('differ in the brief', compare.render('a', 'b', high, low))

    def test_thinking_tokens_are_the_roles_estimates_summed(self):
        a, _ = self.recorded()
        hexdump = next(l for l in a if l['task'] == 'sys-hexdump-rust')
        self.assertEqual(compare.thinking_tokens(hexdump['quick']['breakdown']), 9436)
        b = hexdump['quick']['breakdown']
        b['model']['by_role']['helper'] = dict(b['model']['by_role']['actor'], thinking_tokens_est=64)
        self.assertEqual(compare.thinking_tokens(b), 9500)
        self.assertIsNone(compare.thinking_tokens({'model': {'by_role': {}}}))

    def test_recorded_runs_pair_on_every_task_and_say_the_sample_is_small(self):
        a, b = self.recorded()
        rows, totals, left_out = compare.paired(a, b)
        self.assertEqual(sorted(rows), ['ml-kmeans-python', 'sw-timesheet-hours-python', 'sys-hexdump-rust'])
        self.assertEqual(left_out, {})
        self.assertEqual(rows['ml-kmeans-python']['metrics']['thinking tokens'][0][0], 1687)
        self.assertEqual(rows['ml-kmeans-python']['metrics']['thinking tokens'][1][0], 496)
        self.assertEqual(totals['thinking tokens'], (12060, 7378, 3))
        self.assertEqual(totals['output tokens'], (22949, 19176, 3))
        text = compare.render('qwen4-q8-default', 'qwen4-q8-low', a, b)
        self.assertIn('Small sample: fewer than 3 valid repeats', text)
        self.assertIn('- A: ml-kmeans-python k=1', text)
        self.assertIn('| sys-hexdump-rust * | 1/1 | 1/1 |', text)
        self.assertIn('thinking tokens (sum of task medians over 3 tasks): A 12060, B 7378, change -39 % (noise not estimable at k=1: indistinguishable)', text)
        self.assertIn('reasoning acceso', text)
        self.assertIn('reasoning low', text)

    def test_only_passing_repeats_count_and_a_task_failed_in_one_arm_is_left_out(self):
        a, b = self.recorded()
        kmeans_a = next(l for l in a if l['task'] == 'ml-kmeans-python')
        hexdump_b = next(l for l in b if l['task'] == 'sys-hexdump-rust')
        # A: k-means three times, one failure that ran long and wrote many tokens.
        a = a + [self.repeat(kmeans_a, wall=200.0, output=5000), self.repeat(kmeans_a, 'fail', wall=3000.0, output=90000)]
        # B: hexdump failed in every repeat.
        b = [l for l in b if l['task'] != 'sys-hexdump-rust'] + [self.repeat(hexdump_b, 'fail') for _ in range(3)]
        rows, totals, left_out = compare.paired(a, b)
        self.assertEqual(left_out, {'sys-hexdump-rust': 'no pass in B'})
        kmeans = rows['ml-kmeans-python']
        self.assertEqual(kmeans['k'], (3, 1))
        self.assertEqual(kmeans['pass'], (2, 1))
        (median_a, spread_a, n_a), _ = kmeans['metrics']['output tokens']
        self.assertEqual((median_a, spread_a, n_a), (5397, (5000, 5794), 2))   # the failed 90,000 left out
        (wall_a, wall_spread, _), _ = kmeans['metrics']['wall']
        self.assertEqual((wall_a, wall_spread), (237.85, (200.0, 275.7)))
        text = compare.render('A', 'B', a, b)
        self.assertIn('| ml-kmeans-python * | 2/3 | 1/1 |', text)
        self.assertIn('5397 (5000-5794)', text)
        self.assertIn('Left out of the pairing: sys-hexdump-rust (no pass in B).', text)
        # The first table still shows the failure: x/k and the spread over every valid repeat.
        self.assertIn('4.6 (3.3-50.0)', text)

    def test_three_repeats_are_not_a_small_sample(self):
        a, b = self.recorded()
        a3 = [self.repeat(l) for l in a for _ in range(3)]
        b3 = [self.repeat(l) for l in b for _ in range(3)]
        self.assertEqual(compare.small_samples(a3), {})
        self.assertNotIn('Small sample', compare.render('A', 'B', a3, b3))
        first = a3[0]['task']
        self.assertEqual(compare.small_samples(a3[:2]), {first: 2})

    def test_a_task_in_one_arm_only_is_left_out(self):
        a, b = self.recorded()
        rows, _, left_out = compare.paired(a, [l for l in b if l['task'] != 'ml-kmeans-python'])
        self.assertEqual(left_out, {'ml-kmeans-python': 'only in A'})
        self.assertNotIn('ml-kmeans-python', rows)


class Cost(unittest.TestCase):
    """The cost per passed job (delost study, point 3; coordinator, 2026-12-10): everything an arm spent on
    a task, failed repeats included, divided by its L3 passes."""

    def line(self, run, task, outcome, wall, output=1000, thinking=400, valid=True):
        result = breakdown.breakdown(job_calls(), job_journal(), [])
        result['wall_s'] = wall
        result['model']['output_tokens'] = output
        result['model']['by_role'] = {'actor': {'calls': 3, 'thinking_tokens_est': thinking}}
        return {'task': task, 'outcome': outcome, 'model': run,
                'quick': {'run_id': run, 'label': run, 'valid': valid, 'breakdown': result}}

    def arms(self):
        a = [self.line('A', 't1', 'pass', 60), self.line('A', 't1', 'fail', 120), self.line('A', 't1', 'fail', 180),
             self.line('A', 't2', 'fail', 600), self.line('A', 't2', 'fail', 600), self.line('A', 't2', 'fail', 600),
             self.line('A', 't1', 'invalid', 9000, output=99999, valid=False)]
        b = [self.line('B', 't1', 'pass', 60), self.line('B', 't1', 'pass', 60), self.line('B', 't1', 'pass', 60),
             self.line('B', 't2', 'pass', 300), self.line('B', 't2', 'fail', 300), self.line('B', 't2', 'pass', 300)]
        return a, b

    def row(self, text, task):
        return next(l for l in text.split('## Cost per passed job')[1].splitlines() if l.startswith(f'| {task} '))

    def test_all_valid_repeats_divided_by_the_passes(self):
        a, _ = self.arms()
        t1 = [l for l in a if l['task'] == 't1']
        # 60 + 120 + 180 s over one pass: 6.0 min, not the passing repeat's 1.0 nor the median's 2.0.
        # The invalid 9000 s line is left out.
        self.assertEqual(compare.cost(t1, lambda b: b['wall_s']), (360, 1))
        self.assertEqual(compare.fmt_cost(360, 1, 'min'), '6.0')

    def test_output_tokens_already_hold_the_thinking_and_are_never_added_to_it(self):
        a, b = self.arms()
        cells = [c.strip() for c in self.row(compare.render('A', 'B', a, b), 't1').split('|')[1:-1]]
        # task, L3 A, L3 B, wall A/B/change, output A/B/change, thinking A/B/change
        self.assertEqual(cells[:3], ['t1', '1/3', '3/3'])
        self.assertEqual(cells[3:5], ['6.0', '1.0'])
        self.assertEqual(cells[6:8], ['3000', '1000'])   # 3 x 1000 over one pass; not 3 x 1400
        self.assertEqual(cells[9:11], ['1200', '400'])
        self.assertEqual(cells[5], '-83 %')

    def test_a_task_with_no_pass_shows_no_pass_never_a_number(self):
        a, b = self.arms()
        cells = [c.strip() for c in self.row(compare.render('A', 'B', a, b), 't2').split('|')[1:-1]]
        self.assertEqual(cells[1], '0/3')
        for i in (3, 6, 9):
            self.assertEqual(cells[i], 'no pass')
        for i in (5, 8, 11):
            self.assertEqual(cells[i], '-')
        self.assertEqual(compare.fmt_cost(None, 0, 'n'), 'no pass')

    def test_the_arm_total_counts_the_spend_of_a_task_with_no_pass(self):
        a, b = self.arms()
        totals = compare.cost_totals(a, b, {'t1', 't2'})
        # A: 360 s on t1 + 1800 s on t2, one pass in all: 36.0 min per pass.
        self.assertEqual(totals['wall'], ((2160, 1), (1080, 5)))
        text = compare.render('A', 'B', a, b)
        self.assertIn('- wall per pass over the 2 tasks in both arms: A 36.0 min, B 3.6 min, '
                      'change -90 % (noise not estimated) (L3 passes A 1, B 5)', text)
        self.assertIn('- output tokens per pass over the 2 tasks in both arms: A 6000, B 1200', text)

    def test_the_paired_comparison_counts_only_the_paired_tasks(self):
        a, b = self.arms()
        text = compare.render('A', 'B', a, b).split('## Paired')[1]
        self.assertIn('- wall per pass over the 1 paired tasks: A 6.0 min, B 1.0 min', text)

    def test_an_arm_with_no_pass_at_all_and_a_missing_value(self):
        a, b = self.arms()
        none = [l for l in a if l['task'] == 't2']
        text = compare.render('A', 'B', none, b)
        # B on t2: 900 s over two passes.
        self.assertIn('- wall per pass over the 1 tasks in both arms: A no pass, B 7.5 min, change - (L3 passes A 0, B 2)', text)
        self.assertNotIn('paired tasks: A no pass', text)   # no paired task: no cost line there
        gap = [self.line('A', 't1', 'pass', 60), self.line('A', 't1', 'fail', None)]
        self.assertEqual(compare.cost(gap, lambda b: b['wall_s']), (None, 1))
        self.assertEqual(compare.fmt_cost(None, 1, 'min'), '-')


class Detectable(unittest.TestCase):
    """The minimum detectable difference (coordinator, 2026-12-09): with few repeats, identical runs vary
    more than arms differ, so a difference below what the sample can separate is «indistinguishable»."""

    def test_fisher_exact_two_sided(self):
        self.assertAlmostEqual(compare.fisher_p(0, 3, 3, 3), 0.1)
        self.assertAlmostEqual(compare.fisher_p(3, 3, 3, 3), 1.0)
        # 1/10 against 9/10: a textbook table, two-sided p = 0.0011
        self.assertAlmostEqual(compare.fisher_p(1, 10, 9, 10), 0.001094, places=5)

    def test_three_repeats_of_one_task_can_separate_no_pass_rate(self):
        for passed in range(4):
            self.assertIsNone(compare.min_detectable_passes(passed, 3, 3))

    def test_the_threshold_is_the_smallest_significant_difference(self):
        for passed, runs in ((36, 36), (30, 36), (18, 36), (0, 12)):
            d = compare.min_detectable_passes(passed, runs, runs)
            self.assertIsNotNone(d)
            other = [passed + s * d for s in (1, -1) if 0 <= passed + s * d <= runs]
            self.assertTrue(any(compare.fisher_p(passed, runs, o, runs) < compare.ALPHA for o in other))
            closer = [passed + s * (d - 1) for s in (1, -1) if 0 <= passed + s * (d - 1) <= runs]
            self.assertTrue(all(compare.fisher_p(passed, runs, o, runs) >= compare.ALPHA for o in closer))

    def walls(self, label, task, values):
        lines = []
        for wall in values:
            line = Compare.line(None, label, task, 'pass', wall)
            lines.append(line)
        return lines

    def test_a_clear_speed_up_is_distinguishable_and_noise_is_not(self):
        a = sum((self.walls('A', t, [600, 610, 620]) for t in ('t1', 't2', 't3')), [])
        fast = sum((self.walls('B', t, [300, 305, 310]) for t in ('t1', 't2', 't3')), [])
        same = sum((self.walls('B', t, [605, 615, 600]) for t in ('t1', 't2', 't3')), [])
        rows, totals, _ = compare.paired(a, fast)
        change, threshold = compare.detectable_change(rows, 'wall')
        self.assertAlmostEqual(change, -0.5, places=2)
        self.assertLess(threshold, 0.1)
        self.assertFalse(compare.indistinguishable(change, threshold))
        rows, _, _ = compare.paired(a, same)
        change, threshold = compare.detectable_change(rows, 'wall')
        self.assertTrue(compare.indistinguishable(change, threshold))
        # The same input gives the same threshold: the resampling is seeded.
        self.assertEqual(threshold, compare.detectable_change(rows, 'wall')[1])

    def test_render_prints_the_thresholds_and_marks_small_differences(self):
        rows = compare.read(Paired.FIXTURE)
        a, b = compare.select(rows, 'qwen4-q8-default'), compare.select(rows, 'qwen4-q8-low')
        text = compare.render('qwen4-q8-default', 'qwen4-q8-low', a, b)
        self.assertIn('L3 pass A 3/3, B 3/3: difference 0 runs; detectable from none at this k (Fisher exact, two-sided, alpha 0.05): indistinguishable', text)
        self.assertIn('bootstrap', text)
        self.assertIn('indistinguishable', text.split('## Paired')[1])


if __name__ == '__main__':
    unittest.main()
