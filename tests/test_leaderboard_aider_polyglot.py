"""Dry run of bench/leaderboards/aider_polyglot.py: aider's layout and schema, no model, no GPU.

A two-exercise polyglot tree written here (python, supported; cpp, not supported by the job) is run
through the adapter with a fake earendel-job-runner. Checks: what the job is shown (no tests, no
.meta reference solution, aider's own request text), the two-try protocol, grading with the pristine
tests, .aider.results.json against the fields aider's summarize_results reads, and the stats row
against the field order of polyglot_leaderboard.yml.
"""
import contextlib
import importlib.util
import io
import json
import os
from pathlib import Path
import shlex
import sys
import tempfile
import textwrap
import unittest

ROOT = Path(__file__).resolve().parents[1]
FAKE = ROOT / 'tests' / 'fixtures' / 'aider_polyglot' / 'fake_runner.py'


def load(name, path):
    spec = importlib.util.spec_from_file_location(name, path)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


ap = load('aider_polyglot', ROOT / 'bench' / 'leaderboards' / 'aider_polyglot.py')

# Field names of the Qwen3 32B row in aider/website/_data/polyglot_leaderboard.yml (2025-05-08).
LEADERBOARD_ROW = ['dirname', 'test_cases', 'model', 'edit_format', 'commit_hash', 'pass_rate_1', 'pass_rate_2',
                   'pass_num_1', 'pass_num_2', 'percent_cases_well_formed', 'error_outputs',
                   'num_malformed_responses', 'num_with_malformed_responses', 'user_asks', 'lazy_comments',
                   'syntax_errors', 'indentation_errors', 'exhausted_context_windows', 'prompt_tokens',
                   'completion_tokens', 'test_timeouts', 'total_tests', 'command', 'date', 'versions',
                   'seconds_per_case', 'total_cost']
# Keys aider benchmark.py summarize_results / show_diffs read from .aider.results.json.
AIDER_READS = {'testdir': str, 'testcase': str, 'model': str, 'edit_format': str, 'commit_hash': str,
               'tests_outcomes': list, 'cost': float, 'duration': float, 'test_timeouts': int,
               'num_error_outputs': int, 'num_user_asks': int, 'num_exhausted_context_windows': int,
               'num_malformed_responses': int, 'lazy_comments': int, 'syntax_errors': int,
               'indentation_errors': int, 'prompt_tokens': int, 'completion_tokens': int}
ADDENDUM = '\n####\n\nSENTINEL-ADDENDUM edit only: {file_list}\n'
FAILURES = '\n####\n\nSee the testing errors above. SENTINEL-FAILURES fix {file_list}\n'


def write(path, text):
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(textwrap.dedent(text))


def polyglot(base):
    py = base / 'python' / 'exercises' / 'practice' / 'greet'
    write(py / '.docs' / 'instructions.md', 'Return a greeting that ends with an exclamation mark.\n')
    write(py / '.meta' / 'config.json', json.dumps({'files': {'solution': ['greet.py'], 'test': ['greet_test.py'],
                                                             'example': ['.meta/example.py']}}))
    write(py / '.meta' / 'example.py', "def greet(name):\n    return 'REFERENCE-SOLUTION'\n")
    write(py / 'greet.py', 'def greet(name):\n    pass\n')
    write(py / '.npmrc', 'audit=false\n')
    write(py / 'greet_test.py', """\
        import unittest
        from greet import greet
        class T(unittest.TestCase):
            def test_greet(self):
                self.assertEqual(greet('Ada'), 'Hello, Ada!')
        """)
    cpp = base / 'cpp' / 'exercises' / 'practice' / 'hello'
    write(cpp / '.docs' / 'instructions.md', 'Print hello.\n')
    write(cpp / '.meta' / 'config.json', json.dumps({'files': {'solution': ['hello.cpp'], 'test': ['hello_test.cpp'],
                                                              'example': ['.meta/example.cpp']}}))
    write(cpp / 'hello.cpp', '// stub\n')
    write(cpp / 'hello_test.cpp', '// test\n')
    aider = base.parent / 'aider'
    write(aider / 'benchmark' / 'prompts.py', f'instructions_addendum = {ADDENDUM!r}\ntest_failures = {FAILURES!r}\n')
    return aider


class AiderPolyglotDryRun(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.tmp = tempfile.TemporaryDirectory()
        base = Path(cls.tmp.name)
        exercises = base / 'polyglot-benchmark'
        aider = polyglot(exercises)
        cls.log = base / 'runner-log.jsonl'
        os.environ['FAKE_RUNNER_LOG'] = str(cls.log)
        commands = {'.py': [sys.executable, '-m', 'unittest', 'discover', '-p', '*_test.py'],
                    '.cpp': [sys.executable, '-c', 'import sys; sys.exit(1)']}
        cls.out_parent = base / 'runs'
        # --runner is a command line, split like a shell's: quoted, so a checkout under a folder with spaces
        # (/Volumes/M2 990 PRO/…, the release builds' disk) still starts the fake runner (rc.4 check, 2026-12-06).
        with contextlib.redirect_stdout(io.StringIO()) as printed:
            code = ap.main(['run', '--exercises-dir', str(exercises), '--aider-dir', str(aider),
                            '--out', str(cls.out_parent / 'earendel-dry'), '--model', 'fake-model',
                            '--display-model', 'Earendel (fake)', '--runner', shlex.join([sys.executable, str(FAKE)]),
                            '--test-commands', json.dumps(commands), '--commit-hash', 'abc1234'])
        assert code == 0, printed.getvalue()
        cls.out = next(cls.out_parent.iterdir())
        cls.calls = [json.loads(line) for line in cls.log.read_text().splitlines()]
        cls.py = json.loads((cls.out / 'python/exercises/practice/greet/.aider.results.json').read_text())
        cls.cpp = json.loads((cls.out / 'cpp/exercises/practice/hello/.aider.results.json').read_text())

    @classmethod
    def tearDownClass(cls):
        cls.tmp.cleanup()

    def test_the_job_sees_neither_tests_nor_the_reference_solution(self):
        first = self.calls[0]
        self.assertEqual(first['files'], ['greet.py'])
        request = first['spec']['request']
        self.assertTrue(request.startswith('Return a greeting'))
        self.assertIn('SENTINEL-ADDENDUM edit only: greet.py', request)
        for leaked in ('REFERENCE-SOLUTION', 'assertEqual', 'greet_test'):
            self.assertNotIn(leaked, request)

    def test_the_spec_is_the_bench_job_offline(self):
        spec = self.calls[0]['spec']
        self.assertEqual(spec['task'], {'language': 'python', 'graphical': False, 'desktop': False})
        self.assertEqual((spec['loop'], spec['model'], spec['brief'], spec['acceptance']), ('tool', 'fake-model', True, True))
        self.assertNotIn('web', json.dumps(spec).lower())

    def test_second_try_is_aiders_correction_with_the_test_output(self):
        self.assertEqual(len(self.calls), 2, 'unsupported cpp must not reach the job')
        second = self.calls[1]['spec']['request']
        self.assertTrue(second.startswith('Return a greeting'), 'the correction keeps the exercise')
        self.assertIn('AssertionError', second)
        self.assertIn('SENTINEL-FAILURES fix greet.py', second)
        self.assertEqual(self.py['tests_outcomes'], [False, True])

    def test_results_have_the_fields_aider_reads(self):
        for results in (self.py, self.cpp):
            for key, kind in AIDER_READS.items():
                self.assertIsInstance(results[key], kind, key)
        self.assertEqual(self.py['edit_format'], 'earendel-job')
        tries = self.py['earendel']['tries']
        self.assertEqual([t['accepted'] for t in tries], [True, True])
        self.assertEqual(tries[0]['files'], ['greet.py'], 'the job\'s own test file is not graded')
        self.assertFalse(self.cpp['earendel']['attempted'])
        self.assertEqual(self.cpp['tests_outcomes'], [False])

    def test_evidence_keeps_every_runner_line_and_the_transcript(self):
        evidence = self.out / 'python/exercises/practice/greet/.earendel/try-1'
        self.assertEqual(len((evidence / 'runner.jsonl').read_text().splitlines()), 3)
        self.assertEqual(json.loads((evidence / 'transcript.json').read_text())[1]['content'], 'done')
        self.assertNotIn('payload', json.loads((evidence / 'result.json').read_text()))
        self.assertIn('AssertionError', (evidence / 'tests.txt').read_text())
        self.assertTrue((evidence / 'journal' / 'job-1.jsonl').exists())

    def test_stats_row_matches_the_leaderboard_fields(self):
        row = ap.summarize(self.out)
        self.assertEqual([k for k in LEADERBOARD_ROW if k in row], LEADERBOARD_ROW)
        self.assertEqual(ap.ROW_FIELDS, LEADERBOARD_ROW)
        self.assertEqual((row['test_cases'], row['total_tests']), (2, 2))
        self.assertEqual((row['pass_rate_1'], row['pass_rate_2'], row['pass_num_1'], row['pass_num_2']), ('0.0', '50.0', 0, 1))
        self.assertEqual((row['model'], row['commit_hash'], row['date']), ('Earendel (fake)', 'abc1234', self.out.name[:10]))
        extra = row['earendel']
        self.assertEqual((extra['attempted'], extra['accepted'], extra['false_accepts'], extra['accepted_pass_rate']),
                         (1, 1, 0, '100.0'))
        lines = ap.format_row(row)
        self.assertTrue(lines[0].startswith('- dirname: '))
        self.assertTrue(all(line.startswith('  ') for line in lines[1:]))

    def test_a_seeded_sample_draws_only_supported_exercises_and_repeats(self):
        exercises = Path(self.tmp.name) / 'polyglot-benchmark'
        first = ap.exercise_dirs(exercises, sample=5, seed=7)
        self.assertEqual([d.name for d in first], ['greet'])
        self.assertEqual(first, ap.exercise_dirs(exercises, sample=5, seed=7))

    def run_again(self, runner, *extra):
        exercises = Path(self.tmp.name) / 'polyglot-benchmark'
        out = Path(self.tmp.name) / 'more' / f'2026-01-01-00-00-00--{len(list((Path(self.tmp.name) / "more").glob("*"))) if (Path(self.tmp.name) / "more").exists() else 0}'
        with contextlib.redirect_stdout(io.StringIO()) as printed:
            code = ap.main(['run', '--exercises-dir', str(exercises), '--aider-dir', str(Path(self.tmp.name) / 'aider'),
                            '--out', str(out), '--model', 'm', '--display-model', 'd', '--runner', runner,
                            '--test-commands', json.dumps({'.py': [sys.executable, '-c', 'import sys; sys.exit(1)'],
                                                           '.cpp': [sys.executable, '-c', 'import sys; sys.exit(1)']}),
                            '--commit-hash', 'x', '--languages', 'python', *extra])
        return code, out, printed.getvalue()

    def test_a_harness_error_stops_the_run_and_scores_nothing(self):
        code, out, printed = self.run_again(shlex.join([sys.executable, '-c', 'print(1)']))
        self.assertEqual(code, 3)
        greet = out / 'python/exercises/practice/greet'
        self.assertFalse((greet / '.aider.results.json').exists())
        self.assertTrue((greet / '.earendel/try-1/harness-error.json').exists())
        self.assertIn('harness error', printed)

    def test_the_budget_stops_new_exercises(self):
        code, out, printed = self.run_again(shlex.join([sys.executable, str(FAKE)]), '--budget-hours', '1', '--reserve-minutes', '120')
        self.assertEqual(code, 0)
        self.assertIn('budget:', printed)
        self.assertFalse((out / 'python/exercises/practice/greet/.aider.results.json').exists())

    def test_a_runner_without_a_result_is_a_harness_error_not_a_pass(self):
        with tempfile.TemporaryDirectory() as tmp:
            job = ap.run_job(shlex.join([sys.executable, '-c', 'print(1)']), {'request': 'x'}, Path(tmp))
            self.assertEqual((job['event'], job['ok']), ('harness_error', False))


if __name__ == '__main__':
    unittest.main()
