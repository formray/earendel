"""bench/reasoning: the pure parts of the reasoning-table scripts (no model, no server)."""
import importlib.util
import json
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]


def load(name):
    spec = importlib.util.spec_from_file_location(f"reasoning_{name}", ROOT / "bench/reasoning" / f"{name}.py")
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


class OneshotTests(unittest.TestCase):
    def setUp(self):
        self.m = load("oneshot")

    def test_a_level_splits_template_variables_from_request_fields(self):
        self.assertEqual(self.m.parse_level('off={"chat_template_kwargs": {"reasoning_effort": "off"}}'),
                         ("off", {"reasoning_effort": "off"}, {}))
        self.assertEqual(self.m.parse_level('b384={"chat_template_kwargs": {"enable_thinking": true}, "thinking_budget_tokens": 384}'),
                         ("b384", {"enable_thinking": True}, {"thinking_budget_tokens": 384}))

    def test_the_longest_code_block_is_the_answer(self):
        text = "intro\n```python\nprint(1)\n```\nthen\n```python\nimport sys\nprint(sys.argv)\n```\n"
        self.assertEqual(self.m.code_of(text), "import sys\nprint(sys.argv)\n")
        self.assertIsNone(self.m.code_of("no code"))

    def test_the_verifier_verdict_needs_its_pass_lines(self):
        self.assertEqual(self.m.verdict_of(0, "PASS: all 7 inputs\n")[0], "pass")
        self.assertEqual(self.m.verdict_of(1, "FAIL: count 5916 != 5914\n"), ("fail", "FAIL: count 5916 != 5914"))
        self.assertEqual(self.m.verdict_of(0, "")[0], "error exit 0", "exit 0 without a PASS line is not a pass")

    def test_the_default_tasks_exist(self):
        for task in self.m.DEFAULT_TASKS.split(","):
            self.assertTrue((ROOT / "bench/tasks" / task / "task.json").exists(), task)


class MeasureTests(unittest.TestCase):
    def test_a_split_gguf_counts_every_part(self):
        m = load("measure")
        self.assertEqual([p.name for p in m.split_parts("/x/Q-00001-of-00003.gguf")],
                         ["Q-00001-of-00003.gguf", "Q-00002-of-00003.gguf", "Q-00003-of-00003.gguf"])
        self.assertEqual(m.split_parts("/x/m.gguf"), [Path("/x/m.gguf")])


class SummarizeTests(unittest.TestCase):
    def test_attempts_join_their_label_and_levels_follow_effort_order(self):
        s = load("summarize")
        row = lambda label, level, verdict: json.dumps({"label": label, "task": "t1", "level": level, "verdict": verdict,
                                                        "wall_s": 10, "first_answer_s": 2, "thinking_tokens": 100, "tok_s": 20})
        out = s.tables([row("q4", "high", "pass"), row("q4", "off", "fail"), row("q4-r2", "high", "fail")])
        self.assertIn("## q4\n", out)
        self.assertNotIn("## q4-r2", out)
        self.assertIn("| high | 1/2 |", out)
        self.assertLess(out.index("| off |"), out.index("| high |"))
        self.assertIn("| t1 | ✗ | ✓ ✗ |", out)


class ScoreRoutingTests(unittest.TestCase):
    def test_accept_lists_and_runtimes_count(self):
        r = load("score_routing")
        rows = [
            {"set": "s", "id": "1", "expected": {"route": "develop", "runtime": "python"}, "route": "develop", "runtime": "python", "source": "model", "seconds": 1.0},
            {"set": "s", "id": "2", "expected": {"route": "develop", "runtime": "python"}, "route": "develop", "runtime": "node", "source": "model", "seconds": 2.0},
            {"set": "s", "id": "3", "expected": {"route": "answer", "accept": ["research"]}, "route": "research", "source": "rule", "seconds": 0.1},
        ]
        s = r.score(rows)["s"]
        self.assertEqual((s["n"], s["ok"], s["model"]), (3, 2, 2))
        self.assertEqual(len(s["wrong"]), 1)


if __name__ == "__main__":
    unittest.main()
