"""Synthetic scoring fixtures only. There are no model measurements in this test."""
import csv
import io
import unittest
from copy import deepcopy
from light_chat30 import tasks, SETS
from medium_score import DIGEST, SETTINGS, IDS, WORK, SUITE, GIB, normalized, score


def cohort():
    models = {}
    for i, key in enumerate(("a", "b", "c")):
        runs = []
        for j in range(2):
            start = (i if j == 0 else 5 - i) * 10**12
            cases = [dict(id=k, elapsed_ms=(2000, 5000, 10000)[i], status="complete", correct=True,
                          **({"autonomous": True} if k in WORK else {})) for k in (IDS if j == 0 else IDS[::-1])]
            runs.append(dict(settings=deepcopy(SETTINGS), sha256=[key*64], start_ns=start, end_ns=start+10**12,
                             rss_bytes=(5, 16, 40)[i]*GIB, pressure="normal", swap_growth_bytes=0, cases=cases))
        models[key] = runs
    return dict(models=models, references=dict(Light="a", Medium="b", Heavy="c"), suite_sha256=DIGEST)


def fail(data, name, ids):
    for run in data["models"][name]:
        for row in run["cases"]:
            if row["id"] in ids:
                row["correct"] = False


class MediumScore(unittest.TestCase):
    def test_light_anchors_cannot_drift(self):
        anchors = [c for c in SUITE["cases"] if "light_chat30_id" in c]
        self.assertEqual(len(anchors), 3)
        originals = list(tasks())
        for case in anchors:
            i = int(case["light_chat30_id"])-1
            self.assertEqual(originals[i]["request"], case["request"])
            item = SETS[i % len(SETS)][i // len(SETS)]
            expected = SUITE["expected"][case["id"]]
            if expected["kind"] == "attachment_csv":
                self.assertEqual(expected["name"], item[0])
                self.assertEqual(expected["rows"], list(csv.reader(io.StringIO(item[2]))))
            else:
                self.assertEqual(expected["value"], item[1])

    def test_scales_and_weights(self):
        for profile in SUITE["profiles"].values():
            self.assertEqual(sum(profile["weights"].values()), 100)
            for k in ("rss_gib_target_limit", "median_ms_target_limit"):
                a, b = profile[k]
                self.assertEqual([normalized(x, [a, b]) for x in (0, a, (a+b)/2, b, b+1)], [1, 1, .5, 0, 0])
        data = cohort()
        models = score(data)["models"]
        self.assertAlmostEqual(models["b"]["profiles"]["Medium"]["points"], 45 + 20 + 16 + 15)
        self.assertFalse(models["b"]["profiles"]["Light"]["eligible"])
        self.assertTrue(models["a"]["profiles"]["Heavy"]["eligible"])

    def test_profile_fit_does_not_imply_upgrade_value(self):
        data = cohort()
        b = score(data)["models"]["b"]
        self.assertTrue(b["profiles"]["Medium"]["eligible"])
        self.assertFalse(b["upgrade"]["Medium"]["worth_upgrade"])
        self.assertFalse(b["medium_value"]["advantage"])
        fail(data, "a", ["04", "05", "06"])
        fail(data, "b", ["04"])
        result = score(data)["models"]
        self.assertTrue(result["b"]["upgrade"]["Medium"]["worth_upgrade"])
        self.assertTrue(result["b"]["medium_value"]["advantage"])
        self.assertTrue(result["c"]["upgrade"]["Heavy"]["worth_upgrade"])
        # Exactly 20% less RAM suffices, even if the time saving is below 25%.
        for r in data["models"]["c"]:
            r["rss_bytes"] = 20 * GIB
            for row in r["cases"]:
                row["elapsed_ms"] = 6000
        self.assertTrue(score(data)["models"]["b"]["medium_value"]["advantage"])
        for r in data["models"]["c"]:
            r["rss_bytes"] -= 1
        self.assertFalse(score(data)["models"]["b"]["medium_value"]["advantage"])
        data.pop("references")
        b = score(data)["models"]["b"]
        self.assertIsNone(b["upgrade"]["Medium"])
        self.assertIsNone(b["medium_value"])
        self.assertTrue(b["profiles"]["Medium"]["eligible"])

    def test_common_success_only_and_two_medians(self):
        data = cohort()
        first, second = data["models"]["a"]
        first["cases"][0].update(correct=False, status="truncated", elapsed_ms=1)
        second["cases"][0].update(autonomous=False)
        for row in second["cases"]:
            row["elapsed_ms"] = 3000
        result = score(data)
        self.assertEqual(result["common_ids"], IDS[1:-1])
        a = result["models"]["a"]
        self.assertEqual(a["disagreements"], ["01", "10"])
        self.assertEqual((a["correct"], a["multistep"], a["autonomous"], a["joint"]), (9, 7, 3, 3))
        self.assertEqual(a["median_ms"], 2500)
        self.assertFalse(a["profiles"]["Heavy"]["eligible"])

    def test_no_composite_when_samples_or_workflows_are_insufficient(self):
        for ids in (["01", "02", "04", "05", "06", "07"], ["03", "08", "09"]):
            data = cohort()
            fail(data, "a", ids)
            result = score(data)
            self.assertFalse(result["comparable_time"])
            b = result["models"]["b"]
            self.assertIsNone(b["profiles"]["Medium"]["points"])
            self.assertIsNone(b["profiles"]["Medium"]["eligible"])
            self.assertIsNone(b["upgrade"]["Medium"])
            self.assertIsNone(b["median_ms"])

    def test_inclusive_limits_fail_over_budget_and_pressure(self):
        data = cohort()
        fail(data, "b", ["04", "05"])
        for r in data["models"]["b"]:
            r.update(rss_bytes=32 * GIB, swap_growth_bytes=GIB)
            for case in r["cases"]:
                case["elapsed_ms"] = 20000
        p = score(data)["models"]["b"]["profiles"]["Medium"]
        self.assertTrue(p["eligible"])
        self.assertEqual(p["points"], 56)
        for change in (dict(rss_bytes=32*GIB+1), dict(swap_growth_bytes=GIB+1), dict(pressure="warning")):
            copy = deepcopy(data)
            copy["models"]["b"][0].update(change)
            p = score(copy)["models"]["b"]["profiles"]["Medium"]
            self.assertFalse(p["eligible"])
            self.assertIsNone(p["points"])
        for row in data["models"]["b"][0]["cases"]:
            row["elapsed_ms"] += 1
        self.assertIn("speed", score(data)["models"]["b"]["profiles"]["Medium"]["failed"])

    def test_resource_pressure_on_reference_cannot_make_medium_look_better(self):
        for ref, change in (("a", dict(pressure="warning")), ("c", dict(swap_growth_bytes=GIB+1))):
            data = cohort()
            fail(data, "a", ["04", "05", "06"])
            self.assertTrue(score(data)["models"]["b"]["medium_value"]["advantage"])
            data["models"][ref][1].update(change)
            result = score(data)["models"]
            self.assertFalse(result[ref]["pressure_ok"])
            self.assertTrue(result["b"]["profiles"]["Medium"]["eligible"])
            self.assertIsNone(result["b"]["medium_value"])
            if ref == "a":
                self.assertIsNone(result["b"]["upgrade"]["Medium"])

    def test_operational_thresholds_are_distinct_from_correct_content(self):
        data = cohort()
        fail(data, "b", ["03", "08"])
        data["models"]["b"][0]["cases"][-1]["autonomous"] = False
        b = score(data)["models"]["b"]
        self.assertEqual((b["correct"], b["autonomous"], b["joint"]), (8, 3, 1))
        self.assertEqual(b["profiles"]["Medium"]["failed"], ["joint"])

    def test_reject_incomplete_or_unmatched_evidence(self):
        for mutate in (
            lambda d: d.pop("suite_sha256"),
            lambda d: d["references"].update(Medium="unknown"),
            lambda d: d["models"]["b"].pop(),
            lambda d: d["models"]["a"][0]["cases"].pop(),
            lambda d: d["models"]["b"][0]["cases"][0].update(id="02"),
            lambda d: d["models"]["b"][0]["cases"][2].pop("autonomous"),
            lambda d: d["models"]["b"][0]["cases"][0].update(elapsed_ms=float("nan")),
            lambda d: d["models"]["c"][0]["cases"][0].update(status="infra_error"),
            lambda d: d["models"]["c"][0]["cases"][0].update(status="model_error", correct=True),
            lambda d: d["models"]["c"][0]["cases"][0].update(correct=1),
            lambda d: d["models"]["a"][1].update(sha256=["0"*64]),
            lambda d: d["models"]["b"][0].update(start_ns=0),
            lambda d: d["models"]["a"][0].update(end_ns=10),
            lambda d: d["models"]["a"][0].pop("rss_bytes"),
            lambda d: d["models"]["a"][0]["settings"].update(quant="Q4_K_M"),
            lambda d: d["models"]["c"][1]["settings"].update(output_tokens_per_call=1024),
        ):
            with self.assertRaises(ValueError):
                data = cohort()
                mutate(data)
                score(data)


if __name__ == "__main__":
    unittest.main()
