"""Protocol checks for the local Light comparison. No inference."""
import unittest
from copy import deepcopy
from light_report import summarize, request_id
from light_compare import CASES, score


class LightScoring(unittest.TestCase):
    def test_numeric_fields_accept_numbers_reject_booleans_and_duplicates(self):
        target = CASES[16][1]
        self.assertTrue(score('{"kept":1.0,"color":"blue"}', [], target))
        for value in ('true', '"1"', '2,"kept":1'):
            self.assertFalse(score('{"color":"blue","kept":' + value + '}', [], target))
        for suffix in ('.', ' extra'):
            self.assertFalse(score('{"kept":1,"color":"blue"}' + suffix, [], target))

    def test_no_invented_digit_sequences_or_extra_actions(self):
        self.assertFalse(score('5 0', [], '50'))
        self.assertTrue(score('  sì. ', [], 'SI'))
        self.assertTrue(score('Y, Z, X', [], 'Y,Z,X'))
        self.assertFalse(score('Y, Z, X', [{}], 'Y,Z,X'))

    def test_arguments_and_cardinality(self):
        tool = {'function': {'name':'meteo', 'arguments':'{"citta":"Bari"}'}}
        name = CASES[10][1]
        self.assertTrue(score('', [tool], name))
        self.assertFalse(score('', [tool, tool], name))
        self.assertFalse(score('', [tool], CASES[9][1]))
        self.assertFalse(score('', [{'function':{'name':'meteo','arguments':'{"citta":"Roma","citta":"Bari"}'}}], name))
        self.assertFalse(score('Roma', [tool], 'Roma'))


class LightReport(unittest.TestCase):
    def setUp(self):
        self.pin = dict(sha256='a'*64, name='fixture', file='data.gguf', size='3B')
        self.a = dict(**self.pin, limit=512, context=32768, thinkingRequested=False,
                      started='10', ended='11', warmup=True, samples=[[10, 4_000_000_000, 1]],
                      meta=dict(n_params=3_000_000_000, size=1_875_000_000),
                      answers=[dict(case=i, requestSha256=request_id(i), success=True,
                                    promptTokens=10, outputTokens=1, toolNames=[], ms=50, finish='stop')
                               for i in range(1, 21)])
        self.b = deepcopy(self.a)
        self.b.update(started='12', ended='13')

    def test_requires_both_passes_for_each_answer(self):
        self.b['answers'][9].update(success=False, finish='length', outputTokens=512)
        self.a['answers'][16].update(success=False, reasoning=True)
        t = summarize(self.pin, self.a, self.b)
        self.assertEqual((t['matches'], t['strict'], t['tools'], t['truncated']), (18, 11, 1, 1))
        self.assertEqual(t['reasoningCount'], 1)
        self.assertEqual(t['promptTokens'], 400)
        self.assertTrue(t['avoidedTool'])
        self.b['answers'][11].update(toolNames=['meteo'], success=False)
        self.assertFalse(summarize(self.pin, self.a, self.b)['avoidedTool'])
        self.assertEqual((t['rssGB'], t['bitsPerWeight']), (4, 5))

    def test_refuses_mixed_or_duplicate_passes(self):
        for mismatch in [dict(context=65536), dict(limit=1024), dict(started='10'),
                         dict(sha256='b'*64), dict(thinkingRequested=True), dict(answers=[])]:
            with self.assertRaises(ValueError):
                summarize(self.pin, self.a, dict(self.b, **mismatch))
        self.b['answers'][0]['requestSha256'] = request_id(2)
        with self.assertRaises(ValueError):
            summarize(self.pin, self.a, self.b)


if __name__ == '__main__':
    unittest.main()
