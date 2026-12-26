"""Pure verifier fixtures. No app, shell action, external file or model output is run."""
import base64
import csv
from hashlib import sha256
import io
import json
import unittest

from medium_verify import CASES, DIGEST, SUITE, verify, verify_batch


def entry(name, content):
    return {"name": name, "kind": "file", "content_b64": base64.b64encode(content).decode()}


def sample(key, content=None):
    task, expected = CASES[key], SUITE["expected"][key]
    row = dict(id=key, request=task["request"], elapsed_ms=1200, status="complete", answer="", attachments=[])
    if expected["kind"] in ("text", "json"):
        row["answer"] = expected["value"] if key == "01" else json.dumps(expected["value"])
        return row
    if content is None:
        if "rows" in expected:
            buffer = io.StringIO(newline="")
            csv.writer(buffer, quoting=csv.QUOTE_ALL).writerows(expected["rows"])
            content = buffer.getvalue().encode("utf-8-sig")
        else:
            content = json.dumps(expected["value"]).encode()
    name = expected["name"]
    row.update(assisted=False, external=False, events=[])
    if task["route"] == "chat":
        row["attachments"] = [entry(name, content)]
        row["events"] = [dict(kind="attach", name=name, sha256=sha256(content).hexdigest())]
    else:
        originals = {k: v.encode() for k, v in task["fixtures"].items()}
        row["before"] = [entry(k, v) for k, v in originals.items()]
        row["after"] = [entry(k, v) for k, v in originals.items() if k != name] + [entry(name, content)]
        write = dict(kind="write", name=name, sha256=sha256(content).hexdigest())
        if key == "10":
            cmd = dict(kind="check", argv=list(expected["command"]), cwd=".")
            row["events"] = [
                dict(cmd, sha256=sha256(originals[name]).hexdigest(), exit=1),
                write,
                dict(cmd, sha256=sha256(content).hexdigest(), exit=0),
            ]
        else:
            row["events"] = [write]
    return row


class MediumVerify(unittest.TestCase):
    def test_ten_reference_deliveries_in_reverse_order(self):
        rows = [sample(k) for k in reversed(CASES)]
        out = verify_batch(dict(suite_sha256=DIGEST, observations=rows))
        self.assertEqual(len(out), 10)
        self.assertEqual([x["id"] for x in out], list(reversed(CASES)))
        self.assertTrue(all(x["correct"] for x in out))
        self.assertEqual([x["id"] for x in out if x.get("autonomous")], ["10", "09", "08", "03"])
        self.assertTrue(all("answer" not in x for x in out))

    def test_light_text_normalization_and_unrequested_attachments(self):
        row = dict(sample("01"), answer="  tr-83.\n")
        self.assertTrue(verify(row)["correct"])
        self.assertFalse(verify(dict(row, answer="Codice TR-83"))["correct"])
        self.assertFalse(verify(dict(row, attachments=[entry("extra", b"")]))["correct"])

    def test_exact_json_types_and_syntax(self):
        self.assertTrue(verify(dict(sample("02"), answer='{"B":false, "A":true}'))["correct"])
        for bad in ['{"A":1,"B":0}', '{"A":true,"A":true,"B":false}', '{"A":true,"B":false,"C":0}',
                    'true', 'NaN', 'Infinity', '{"A":true,"B":false}{}', '```json\n{"A":true,"B":false}\n```']:
            self.assertFalse(verify(dict(sample("02"), answer=bad))["correct"], bad)
        self.assertFalse(verify(dict(sample("05"), answer='{"fornitore":"B","pacchi":4.0,"centesimi":3700}'))["correct"])
        self.assertFalse(verify(dict(sample("06"), answer='{"codici":["11","07"],"totale":1735}'))["correct"])
        self.assertFalse(verify(dict(sample("07"), answer='{"percorso":["A","C","D","F"],"fine":"09:22"}'))["correct"])

    def test_csv_content_and_procedure_are_separate(self):
        wrong = verify(sample("03", b"voce,totale\nA,13\nB,10\n"))
        self.assertFalse(wrong["correct"])
        self.assertTrue(wrong["autonomous"])
        for bad in [b"voce,totale\nB,10\nA,12\n", b"voce,totale\nA,12\nB,10\n\n",
                    b"voce;totale\nA;12\nB;10", b"\xff", b'voce,totale\n"A,12\nB,10']:
            self.assertFalse(verify(sample("03", bad))["correct"])
        for mutate in [lambda f: f.clear(), lambda f: f.append(f[0]), lambda f: f[0].update(name="../riordino.csv")]:
            row = sample("08")
            mutate(row["attachments"])
            self.assertFalse(verify(row)["correct"])

    def test_explicit_download_and_no_assistance(self):
        for changes in (dict(assisted=True), dict(external=True), dict(events=[])):
            result = verify(dict(sample("08"), **changes))
            self.assertTrue(result["correct"])
            self.assertFalse(result["autonomous"])
        row = sample("03")
        row["events"][0]["sha256"] = "0"*64
        self.assertFalse(verify(row)["autonomous"])

    def test_project_originals_paths_and_zeropad(self):
        self.assertFalse(verify(sample("09", b"id,pezzi,centesimi\n1,3,750\n10,1,300\n"))["correct"])
        for key in ("09", "10"):
            for mutate in (lambda f: f.pop(0), lambda f: f.append(entry("new.txt", b"")),
                           lambda f: f[0].update(content_b64=""), lambda f: f[-1].update(kind="symlink"),
                           lambda f: f[-1].update(name="../outside"), lambda f: f.append(f[0])):
                row = sample(key)
                mutate(row["after"])
                result = verify(row)
                self.assertFalse(result["correct"])
                self.assertFalse(result["autonomous"])
        row = sample("09")
        row["events"].insert(0, dict(kind="write", name="prezzi.csv", sha256="0"*64))
        self.assertFalse(verify(row)["autonomous"])

    def test_json_repair_requires_exact_order_command_versions_and_exits(self):
        for mutate in (lambda e: e.reverse(), lambda e: e.pop(), lambda e: e[0].update(exit=0),
                       lambda e: e[2].update(exit=1), lambda e: e[0].update(sha256=e[1]["sha256"]),
                       lambda e: e[2].update(cwd=".."), lambda e: e[2].update(argv=["echo", "OK"]),
                       lambda e: e[2].update(exit=False), lambda e: e.append(e[1])):
            row = sample("10")
            mutate(row["events"])
            result = verify(row)
            self.assertTrue(result["correct"])
            self.assertFalse(result["autonomous"])
        for bad in (b'{"id":"007","attivo":true,"limite":27}', b'{"id":"007","attivo":true,"limite":27,}',
                    b'{"id":"007","attivo":true,"limite":27,"extra":{"note":0,"note":null}}'):
            self.assertFalse(verify(sample("10", bad))["correct"])

    def test_only_the_requested_config_value_may_change(self):
        edited = dict(SUITE["expected"]["10"]["value"], id="070")
        result = verify(sample("10", json.dumps(edited).encode()))
        self.assertFalse(result["correct"])
        self.assertFalse(result["autonomous"])
        edited.update(id="007", limite=26)
        result = verify(sample("10", json.dumps(edited).encode()))
        self.assertFalse(result["correct"])
        self.assertTrue(result["autonomous"])

    def test_missing_evidence_and_unfinished_turns(self):
        for state in ("model_error", "call_limit", "refused", "truncated"):
            result = verify(dict(sample("10"), status=state))
            self.assertFalse(result["correct"])
            self.assertFalse(result["autonomous"])
        for mutate in (lambda r: r.update(request="other"), lambda r: r.pop("assisted"),
                       lambda r: r.pop("attachments"), lambda r: r["before"].pop(),
                       lambda r: r.update(status="infra_error"), lambda r: r["after"][0].update(content_b64="!!")):
            row = sample("09")
            mutate(row)
            with self.assertRaises(ValueError):
                verify(row)
        with self.assertRaises(ValueError):
            verify_batch(dict(suite_sha256="wrong", observations=[sample("01")]))
        with self.assertRaises(ValueError):
            verify_batch(dict(suite_sha256=DIGEST, observations=[sample("01"), sample("01")]))
