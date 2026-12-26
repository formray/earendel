"""Offline checks for the external Light grading script. No model or app."""
import json
from pathlib import Path
import tempfile
import unittest

import light_chat30 as suite
from report_light_chat30 import compare, sensitivity


class Evaluation(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.root = Path(self.temp.name)
        self.addCleanup(self.temp.cleanup)

    def test_rounds_do_not_share_prompts_or_expected_results(self):
        requests = list(suite.tasks())
        self.assertEqual(len({t['request'] for t in requests}), 30)
        self.assertEqual([t['group'] for t in requests], list(range(6))*5)
        for t in requests:
            self.assertEqual(set(t), {'id', 'group', 'request'})

    def test_reference_values_and_empty_turns(self):
        for i, t in enumerate(suite.tasks()):
            with self.subTest(case=t['id']):
                expected = suite.SETS[t['group']][i // 6]
                if t['group'] == 5:
                    row = dict(t, status="complete", answer="", files=[{'name': expected[0]}])
                    (self.root/(t['id']+'.csv')).write_text(expected[2].replace('\n','\r\n')+'\r\n')
                else:
                    value = expected[1]
                    row = dict(t, status="complete", answer=value if isinstance(value, str) else json.dumps(value),
                               files=[])
                self.assertTrue(suite.check(row, self.root))
                self.assertFalse(suite.check(dict(row, status="empty"), self.root))
                self.assertFalse(suite.check(dict(row, files=[], answer=""), self.root))

    def test_strict_files_types_and_repeated_keys(self):
        def row(n,answer):
            return dict(list(suite.tasks())[n-1], files=[], status='complete', answer=answer)
        for answer in ('{"A":1,"B":0}', '{"A":false,"A":true,"B":false}', 'LLM: {"A":true,"B":false}'):
            self.assertFalse(suite.check(row(17,answer), self.root))
        self.assertTrue(suite.check(row(17,'{"B":false,"A":true}'),self.root))
        csv = row(30,'citta.csv')
        self.assertFalse(suite.check(csv,self.root))
        csv['files'] = [{'name':'citta.csv'}]
        (self.root/'30.csv').write_text('codice,citta\n1,Torino\n2,Roma')
        self.assertFalse(suite.check(csv,self.root))
        self.assertEqual(sensitivity(row(8,'68,00'), False), (False,True))
        self.assertEqual(sensitivity(row(17,'{"A":1,"B":0}'), False), (False,False))
        self.assertEqual(sensitivity(row(1,'tr-83'), True), (False,True))

    def test_only_shared_correct_answers_enter_the_timing(self):
        def sample(quant, ok, ms):
            return dict(quant=quant,matches=len(ok),rssGB=1,
                        records=[dict(ok=i in ok,ms=ms if i in ok else 1) for i in range(30)])
        a=sample("Q4_K_M", [1,2], 1300)
        b=sample("Q4_K_M", [0,2], 1500)
        c=sample("Q8_0",[3,5], 900)
        compare([a,b,c])
        self.assertEqual((a['common'],a['medianMs']),([3],1300))
        self.assertEqual(c['common'],[4,6])
        compare([a,b,sample('Q4_K_M',[],0)])
        self.assertEqual(a['commonCount'],0)


if __name__ == '__main__':
    unittest.main()
