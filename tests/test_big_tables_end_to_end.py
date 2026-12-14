"""An attached table, end to end without a model (docs/design/big-tables.md).

For each fixture (a ledger shaped like the live receivables file, a large movements CSV, a two-sheet
workbook, an XML export), the chat request Open WebUI sends for «file attached + question» goes
through the host's real routing and the chat filter, the chat's query_table goes through Open
WebUI's file rule and the host's real tables route to DuckDB, and the filter's outlet checks the
answer's figures. Live final28h: every query_table call answered «no table attached», the follow-up
went to run_command, and invented client totals reached the person; each step is asserted here.

The host side is `earendel-tables-check` (host/crates/host/src/bin), built in the same release
profile as the app. EARENDEL_TABLES_CHECK_BIN can name an existing binary. The movements file
has 100,000 rows; EARENDEL_E2E_FULL=1 makes it 2,000,000.
"""
import asyncio
import json
import os
import shutil
import subprocess
import sys
import tempfile
import types
import unittest
from decimal import Decimal
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / 'scripts'))
sys.path.insert(0, str(ROOT / 'tests'))
import big_table_fixtures as fx  # noqa: E402
import context_budget as cb  # noqa: E402
import earendel_tabular as tabular  # noqa: E402
import write_file_tool as tool  # noqa: E402

KEY = 'e2e' * 22
QUESTIONS = json.loads((ROOT / 'tests/live/big_tables_questions.json').read_text(encoding='utf-8'))


def check_binary():
    given = os.environ.get('EARENDEL_TABLES_CHECK_BIN')
    if given:
        return Path(given)
    # CARGO_TARGET_DIR when the build goes elsewhere (the check of 2026-11-26 built on another disk).
    target = Path(os.environ.get('CARGO_TARGET_DIR') or ROOT / 'host/target')
    # Exercise the production card deadline on optimized code. Cargo also checks that the
    # helper matches this checkout when another worktree has used the same target directory.
    subprocess.run(['nice', '-n', '10', 'cargo', 'build', '--locked', '--release', '-q', '-p', 'earendel-host', '--bin', 'earendel-tables-check'],
                   cwd=ROOT / 'host', check=True, env={**os.environ, 'CARGO_BUILD_JOBS': '4'})
    return target / 'release/earendel-tables-check'


def plain(value):
    return format(Decimal(value).quantize(Decimal('0.01')), 'f')


class EndToEnd(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.folder = Path(tempfile.mkdtemp(prefix='earendel-e2e-'))
        cls.uploads = cls.folder / 'uploads'
        cls.uploads.mkdir()
        env = {**os.environ, 'EARENDEL_TABLES_CACHE': str(cls.folder / 'cache')}
        cls.server = subprocess.Popen([str(check_binary()), str(cls.uploads), KEY], stdout=subprocess.PIPE, env=env, text=True)
        port = int(cls.server.stdout.readline().split()[1])
        cls.base = f'http://127.0.0.1:{port}'
        cls.saved_env = {k: os.environ.get(k) for k in ('EARENDEL_TABLES_URL', 'EARENDEL_TABLES_KEY')}
        os.environ['EARENDEL_TABLES_URL'] = f'{cls.base}/earendel/tables'
        os.environ['EARENDEL_TABLES_KEY'] = KEY
        rows = 2_000_000 if os.environ.get('EARENDEL_E2E_FULL') == '1' else 100_000
        cls.fixtures = {}
        for name, made in [('scadenziario.csv', fx.ledger()), ('movimenti.csv', fx.movements(rows)),
                           ('registro.xlsx', fx.workbook()), ('fatture.xml', fx.invoices_xml()),
                           ('scadenziario-complesso.csv', fx.complex_ledger()), ('vuoto.csv', ('x' * 30_000 + '\n', {}))]:
            data, truth = made
            file_id = f'id{len(cls.fixtures)}'
            path = cls.uploads / f'{file_id}_{name}'
            path.write_bytes(data if isinstance(data, bytes) else data.encode('utf-8'))
            cls.fixtures[name] = {'id': file_id, 'path': path, 'truth': truth}

    @classmethod
    def tearDownClass(cls):
        cls.server.terminate()
        cls.server.wait(10)
        for k, v in cls.saved_env.items():
            if v is None:
                os.environ.pop(k, None)
            else:
                os.environ[k] = v
        shutil.rmtree(cls.folder, ignore_errors=True)

    def setUp(self):
        async def owui_accessible(files, user, file_id=None):
            # Open WebUI 0.11.4 tools/builtin.py _get_accessible_chat_files: only items of type "file".
            found = []
            for item in files or []:
                if isinstance(item, dict) and item.get('type', 'file') == 'file' and item.get('id'):
                    entry = next(f for f in self.fixtures.values() if f['id'] == item['id'])
                    found.append(({**item, 'type': 'file'}, types.SimpleNamespace(id=item['id'], filename=item.get('name'),
                                                                               path=entry['path'].name, data={})))
            return found
        tool.ACCESSIBLE_FILES = owui_accessible
        tool.STORED_PATH = lambda file: str(self.uploads / file.path)

    def tearDown(self):
        tool.ACCESSIBLE_FILES = tool.STORED_PATH = None
        cb.file_record = self.original_record if hasattr(self, 'original_record') else cb.file_record

    # -- the request Open WebUI sends, and what each step does with it --------------------------

    def item(self, name):
        f = self.fixtures[name]
        return {'type': 'file', 'file': {'id': f['id'], 'filename': name, 'meta': {'name': name}}, 'id': f['id'], 'url': f['id'],
                'name': name, 'status': 'uploaded', 'size': f['path'].stat().st_size, 'error': '', 'itemId': 'i1', 'context': 'full'}

    def request(self, name, question, follow_up=False):
        item = self.item(name)
        if not follow_up:
            messages = [{'role': 'user', 'content': question, 'files': [item]}]
        else:
            messages = [{'role': 'user', 'content': QUESTIONS[name][0], 'files': [item]},
                        {'role': 'assistant', 'content': 'Ecco il totale.'}, {'role': 'user', 'content': question}]
        body = {'model': 'qwen3.6:35b-coding', 'chat_id': f'chat-{name}', 'id': 'm1', 'files': [item],
                'user_message': {'id': 'u1', 'role': 'user', 'content': question, 'files': [] if follow_up else [item]},
                'messages': messages, 'metadata': {'files': None}}
        body['metadata']['files'] = body['files']
        return body

    def route(self, body, classifier):
        import urllib.request
        payload = json.dumps({'body': {k: v for k, v in body.items() if k != 'metadata'}, 'classifier': classifier}).encode()
        with urllib.request.urlopen(urllib.request.Request(f'{self.base}/route', data=payload, method='POST'), timeout=30) as r:
            return json.loads(r.read())

    def filtered(self, name, question, follow_up=False):
        """The request after the chat filter, as it goes to the model."""
        f = self.fixtures[name]
        body = self.request(name, question, follow_up)
        record = {'status': 'completed', 'name': name, 'path': str(f['path']),
                  'content': tabular.xml_text(f['path']) if name.endswith('.xml') else
                  (tabular.preview_text(f['path']) if name.endswith('.csv') else 'Sheet: Fatture\nRegistro fatture 2026'),
                  'original': None}
        if name.endswith('.csv') and f['path'].stat().st_size <= cb.TABLE_CHARS:
            record['original'] = f['path'].read_bytes().decode('utf-8-sig')

        async def lookup(file_id, user=None):
            return record
        self.original_record = cb.file_record
        cb.file_record = lookup
        asyncio.run(cb.Filter().inlet(body, __user__={'id': 'u1', 'role': 'user'},
                                      __metadata__={'chat_id': body['chat_id'], 'message_id': 'm1', 'files': body['metadata']['files']}))
        return body

    def query(self, body, sql, name=None):
        result = asyncio.run(tool.Tools().query_table(sql=sql, file=name, __files__=body['metadata']['files'], __user__={'id': 'u1'},
                                                      __metadata__={'chat_id': body['chat_id']}))
        result = json.loads(result)
        self.assertTrue(result.get('ok'), result)
        return result['rows']

    def outlet(self, body, answer):
        out = {'chat_id': body['chat_id'], 'messages': [{'role': 'user', 'content': 'domanda'}, {'role': 'assistant', 'content': answer}]}
        asyncio.run(cb.Filter().outlet(out, __user__={'id': 'u1'}))
        return out['messages'][-1]['content']

    # -- the assertions ---------------------------------------------------------------------------

    def test_model_choices_on_tables_reach_the_requested_handler(self):
        for name, questions in QUESTIONS.items():
            self.assertIn(name, self.fixtures)
            for i, question in enumerate(questions):
                for classifier, route in [('reply', 'chat'), ('run_command', 'command'), ('start_project', 'develop')]:
                    answer = self.route(self.request(name, question, follow_up=i > 0), classifier)
                    self.assertEqual(answer['classifier_asked'], 1)
                    self.assertEqual(answer['route']['route'], route, f'{name}: {question} ({classifier}) -> {answer}')

    def test_the_model_request_carries_the_card_and_no_rows(self):
        for name, f in self.fixtures.items():
            if name == 'vuoto.csv':
                continue
            body = self.filtered(name, QUESTIONS[name][0])
            items = [i for group in (body['files'], body['metadata']['files']) for i in group]
            self.assertFalse([i for i in items if i.get('type') == 'file'], f'{name}: a file item would be retrieved by Open WebUI')
            card = tabular.host_table(str(f['path']), name)
            self.assertTrue(card and card.get('ok'), card)
            self.assertEqual(body['files'][0]['content'], card['card_text'], name)
            self.assertIn(cb.QUERY_NOTE, body['messages'][0]['content'])
            # Live final28i: the reminder sits at the end of the person's own message.
            self.assertTrue(body['messages'][-1]['content'].endswith(cb.TABLE_REMINDER), name)
            # No row past the card's sample reaches the model: a marker from deep in the file.
            sent = json.dumps(body, ensure_ascii=False)
            deep = {'scadenziario.csv': '/0500"', 'movimenti.csv': None, 'registro.xlsx': None, 'fatture.xml': 'FT-0200',
                    'scadenziario-complesso.csv': '/060000'}[name]
            if deep:
                self.assertNotIn(deep, sent, name)
            self.assertLess(len(sent), 12_000, f'{name}: {len(sent)} characters sent')
        self.assertTrue(hasattr(tool.Tools, 'query_table'), 'the chat tool module offers query_table')

    def test_the_queries_a_card_suggests_give_the_true_figures(self):
        ledger = self.fixtures['scadenziario.csv']['truth']
        body = self.filtered('scadenziario.csv', QUESTIONS['scadenziario.csv'][0])
        self.assertIn('"Da incassare" number', body['files'][0]['content'])
        self.assertIn('"Ritardo" integer', body['files'][0]['content'])
        self.assertEqual(self.query(body, 'SELECT sum("Da incassare") FROM t'), [[plain(ledger['total'])]])
        self.assertEqual(self.query(body, 'SELECT sum("Da incassare") FROM t WHERE "Ritardo" > 0'), [[plain(ledger['overdue'])]])
        self.assertEqual(self.query(body, 'SELECT sum("Da incassare") FROM t WHERE "Ritardo" > 90'), [[plain(ledger['over90'])]])
        top5 = self.query(body, 'SELECT "Cliente", sum("Da incassare") AS s FROM t GROUP BY 1 ORDER BY s DESC, 1 LIMIT 5')
        self.assertEqual(top5, [[c, plain(v)] for c, v in ledger['top5']])
        self.assertEqual(self.query(body, 'SELECT count(DISTINCT "Cliente") FROM t'), [[str(ledger['clients'])]])
        self.assertIn(f'{ledger["clients"]} distinct', body['files'][0]['content'], 'the card counts exactly')

        moves = self.fixtures['movimenti.csv']['truth']
        body = self.filtered('movimenti.csv', QUESTIONS['movimenti.csv'][0])
        self.assertIn('"Importo" number (decimal comma in the file)', body['files'][0]['content'])
        self.assertEqual(self.query(body, 'SELECT count(*), sum("Importo") FROM t'), [[str(moves['rows']), plain(moves['total'])]])
        by_agent = self.query(body, 'SELECT "Agente", sum("Importo") FROM t GROUP BY 1 ORDER BY 1')
        self.assertEqual(by_agent, [[a, plain(v)] for a, v in sorted(moves['by_agent'].items())])
        open90 = self.query(body, "SELECT sum(\"Importo\") FROM t WHERE \"Pagato\" = 'no' AND \"Scadenza\" < oggi() - INTERVAL 90 DAY")
        self.assertEqual(open90, [[plain(moves['over90_open'])]])

        book = self.fixtures['registro.xlsx']['truth']
        body = self.filtered('registro.xlsx', QUESTIONS['registro.xlsx'][0])
        self.assertIn('Table fatture (sheet "Fatture")', body['files'][0]['content'])
        self.assertEqual(self.query(body, 'SELECT sum("Importo") FROM fatture'), [[plain(book['total'])]])
        self.assertEqual(self.query(body, 'SELECT "Cliente", sum("Importo") s FROM fatture GROUP BY 1 ORDER BY s DESC LIMIT 3'),
                         [[c, plain(v)] for c, v in book['top3']])
        self.assertEqual(self.query(body, 'SELECT sum("Valore") FROM note'), [[plain(book['notes_total'])]])

        xml = self.fixtures['fatture.xml']['truth']
        body = self.filtered('fatture.xml', QUESTIONS['fatture.xml'][0])
        self.assertIn('one row per <fattura>', body['files'][0]['content'])
        self.assertEqual(self.query(body, 'SELECT count(*), sum(totale) FROM t'), [[str(xml['records']), plain(xml['total'])]])
        self.assertEqual(self.query(body, 'SELECT count(*) FROM riga'), [[str(xml['lines'])]])
        joined = self.query(body, 'SELECT t."cliente/nome", sum(r.importo) s FROM t JOIN riga r USING (_record) GROUP BY 1 ORDER BY s DESC LIMIT 3')
        self.assertEqual(joined, [[c, plain(v)] for c, v in xml['top3']])

    def test_the_complex_ledger_answers_every_truth_exactly(self):
        """Live final28i: the coordinator's messy ledger (two title lines, quoted notes with «;», quotes and
        newlines, credit notes, EUR and USD). Every answer of its truth.json, by the SQL a model would write
        from the card, against the extraction date 03/11/2026."""
        t = self.fixtures['scadenziario-complesso.csv']['truth']
        body = self.filtered('scadenziario-complesso.csv', QUESTIONS['scadenziario-complesso.csv'][0])
        card = body['files'][0]['content']
        self.assertIn('2 title line(s) above the header skipped', card)
        self.assertIn('"Residuo" number (decimal comma in the file)', card)
        self.assertIn('"Scadenza" date (dd/mm/yyyy in the file)', card)
        # Each SQL is the one the card leads to for the person's question in big_tables_questions.json
        # (index in comments): «in euro» filters the currency column, dates compare with DATE literals.
        q = lambda sql: self.query(body, sql, 'scadenziario-complesso.csv')
        ref, eur = "DATE '2026-11-03'", "\"Valuta\" = 'EUR'"
        self.assertEqual(q('SELECT count(*), count(DISTINCT "Cliente") FROM t'), [[str(t['righe']), str(t['clienti'])]])
        self.assertEqual(q(f'SELECT sum("Residuo") FROM t WHERE {eur}'), [[plain(t['residuo_eur'])]])
        self.assertEqual(q('SELECT sum("Residuo") FROM t WHERE "Valuta" = \'USD\''), [[plain(t['residuo_usd'])]])
        self.assertEqual(q(f'SELECT sum("Residuo") FROM t WHERE {eur} AND "Scadenza" < {ref}'), [[plain(t['scaduto_eur'])]])
        over90 = f'{eur} AND "Residuo" <> 0 AND "Scadenza" < {ref} - INTERVAL 90 DAY'
        self.assertEqual(q(f'SELECT sum("Residuo") FROM t WHERE {over90}'), [[plain(t['oltre90_eur'])]])
        self.assertEqual(q(f'SELECT count(*) FROM t WHERE {over90} AND "Tipo" = \'Fattura\''), [[str(t['fatture_oltre90'])]])
        self.assertEqual(q(f'SELECT "Cliente", sum("Residuo") s FROM t WHERE {eur} GROUP BY 1 ORDER BY s DESC LIMIT 5'),
                         [[c, plain(v)] for c, v in t['top5_clienti_residuo_eur']])
        agents = q(f'SELECT coalesce("Agente", \'\'), sum("Residuo") FROM t WHERE {eur} AND "Residuo" <> 0 AND "Scadenza" < {ref} GROUP BY 1 ORDER BY 1')
        self.assertEqual(agents, [[a, plain(v)] for a, v in sorted(t['scaduto_per_agente_eur'].items())])
        years = q(f'SELECT year("Data documento"), sum("Residuo") FROM t WHERE {eur} GROUP BY 1 ORDER BY 1')
        self.assertEqual(years, [[str(y), plain(v)] for y, v in sorted(t['residuo_per_anno_documento_eur'].items()) if v != 0])
        regions = q(f'SELECT "Regione", sum("Residuo") FROM t WHERE {over90} GROUP BY 1 ORDER BY 1')
        self.assertEqual(regions, [[r, plain(v)] for r, v in sorted(t['oltre90_per_regione_eur'].items())])
        self.assertEqual(q(f'SELECT sum("Residuo") FROM t WHERE {eur} AND "Scadenza" BETWEEN {ref} AND DATE \'2026-11-30\''),
                         [[plain(t['non_scaduto_entro_30_11_2026_eur'])]])
        self.assertEqual(q('SELECT count(*), sum("Importo") FROM t WHERE "Tipo" = \'Nota di credito\''),
                         [[str(t['note_di_credito']), plain(t['note_di_credito_importo'])]])
        notes = q('SELECT "Note" FROM t WHERE "Note" LIKE \'contestazione%\' LIMIT 1')
        self.assertEqual(notes, [['contestazione su riga 2\nattesa nota di credito']], 'a quoted note keeps its newline')

    def test_a_sum_over_two_currencies_is_flagged_and_relayed(self):
        """Live final28j: every «in euro» question summed EUR and USD and called it EUR."""
        t = self.fixtures['scadenziario-complesso.csv']['truth']
        body = self.filtered('scadenziario-complesso.csv', QUESTIONS['scadenziario-complesso.csv'][1], follow_up=True)
        self.assertIn('"Valuta" text, 2 distinct, values: EUR | USD — a currency: never add up amounts of different currencies',
                      body['files'][0]['content'])
        self.assertIn('valuta', cb.TABLE_REMINDER)

        def raw(sql):
            return json.loads(asyncio.run(tool.Tools().query_table(sql=sql, file='scadenziario-complesso.csv', __files__=body['metadata']['files'],
                                                                   __user__={'id': 'u1'}, __metadata__={'chat_id': body['chat_id']})))
        mixed = raw('SELECT sum("Residuo") FROM t')
        self.assertEqual(mixed['rows'], [[plain(t['residuo_eur'] + t['residuo_usd'])]])
        self.assertTrue(mixed['warning'].startswith('somma di valute diverse'), mixed)
        silent = self.outlet(body, f'Il residuo totale in euro è {fx.italian(t["residuo_eur"] + t["residuo_usd"])} €.')
        self.assertIn('somma di valute diverse', silent.splitlines()[-1], 'the answer that forgot it gets the warning')
        split = raw('SELECT "Valuta", sum("Residuo") FROM t GROUP BY 1 ORDER BY 1')
        self.assertNotIn('warning', split)
        self.assertEqual(split['rows'], [['EUR', plain(t['residuo_eur'])], ['USD', plain(t['residuo_usd'])]])

    def test_an_insight_cites_figures_only_from_the_right_rows(self):
        """Live final28k: an open answer quoted single documents as clients' totals and wrote USD with €.
        Real results from the ledger, the outlet checks each figure against its row."""
        t = self.fixtures['scadenziario-complesso.csv']['truth']
        question = QUESTIONS['scadenziario-complesso.csv'][-1]
        body = self.filtered('scadenziario-complesso.csv', question, follow_up=True)
        self.assertTrue(body['messages'][-1]['content'].endswith(cb.OPEN_REMINDER), 'an open question gets the per-figure reminder')
        q = lambda sql: self.query(body, sql, 'scadenziario-complesso.csv')
        single = q("SELECT \"Cliente\", \"Residuo\" FROM t WHERE \"Valuta\" = 'EUR' ORDER BY 2 DESC LIMIT 3")
        top = q("SELECT \"Cliente\", sum(\"Residuo\") s FROM t WHERE \"Valuta\" = 'EUR' GROUP BY 1 ORDER BY s DESC LIMIT 3")
        usd = q("SELECT sum(\"Residuo\") FROM t WHERE \"Valuta\" = 'USD'")[0][0]
        client, total = top[0][0], fx.italian(Decimal(top[0][1]))
        good = f'{client} ha il residuo più alto: {total} €.'
        self.assertEqual(self.outlet(body, good), good)
        doc_client, doc_amount = single[0][0], fx.italian(Decimal(single[0][1]))
        if doc_amount != total:
            flagged = self.outlet(body, f'{doc_client} deve {doc_amount} €.')
            self.assertIn(doc_amount, flagged.splitlines()[-1], 'a single document quoted as the client\'s total')
        flagged = self.outlet(body, f'Il residuo in dollari è di {fx.italian(Decimal(usd))} €.')
        self.assertIn(fx.italian(Decimal(usd)), flagged.splitlines()[-1], 'USD written with €')
        self.assertEqual(Decimal(usd), t['residuo_usd'])

    def test_a_table_that_cannot_be_prepared_says_why_and_gives_no_figure(self):
        body = self.filtered('vuoto.csv', 'Quanto vale il totale del file allegato?')
        item = body['files'][0]
        self.assertEqual(item['type'], 'text')
        self.assertTrue(item['content'].startswith(cb.UNPREPARED_LINE + ': '), item)
        self.assertIn('fewer than two lines', item['content'])
        self.assertIn(cb.UNPREPARED_LINE, body['messages'][0]['content'])
        self.assertEqual(self.outlet(body, 'Il totale è 1.234,56 €.'),
                         'Il totale è 1.234,56 €.\n\n_' + tabular.unverified_note(['1.234,56'], queried=False) + '_')
        result = json.loads(asyncio.run(tool.Tools().query_table(sql='SELECT 1', __files__=body['metadata']['files'],
                                                                 __user__={'id': 'u1'}, __metadata__={'chat_id': body['chat_id']})))
        self.assertIn('Non riesco a preparare la tabella', result['error'])

    def test_an_answer_quotes_only_figures_a_query_gave(self):
        ledger = self.fixtures['scadenziario.csv']['truth']
        body = self.filtered('scadenziario.csv', QUESTIONS['scadenziario.csv'][0])
        total = self.query(body, 'SELECT sum("Da incassare") FROM t')[0][0]
        written = fx.italian(Decimal(total))
        self.assertEqual(self.outlet(body, f'In totale ci sono {written} € da incassare.'), f'In totale ci sono {written} € da incassare.')
        flagged = self.outlet(body, f'In totale {written} €, di cui 12.345,67 € oltre 90 giorni.')
        self.assertIn('12.345,67', flagged.split('\n')[-1], 'the figure no query gave is named')
        self.assertIn('Attenzione', flagged)
        # The tool missing (no query ever answered in this chat): the answer stays and its figures are
        # named as not from the table (A8, 0.6.0-rc.1: replacing it lost what a picture had given).
        body = self.filtered('fatture.xml', QUESTIONS['fatture.xml'][0])
        body['chat_id'] = 'chat-without-queries'
        tabular.table_turn('chat-without-queries', True)
        out = self.outlet(body, 'Il totale è 98.765,43 €.')
        self.assertEqual(out, 'Il totale è 98.765,43 €.\n\n_' + tabular.unverified_note(['98.765,43'], queried=False) + '_')
        self.assertNotIn(plain(ledger['total']), out)


if __name__ == '__main__':
    unittest.main()
