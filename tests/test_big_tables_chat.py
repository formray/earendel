"""A table attached in chat goes to the host's table engine, never to retrieval (docs/design/big-tables.md).

Live final28f (2026-11-03): a 174 KB CSV made the chat wait more than twelve minutes while Open WebUI
embedded its rows on the CPU. Now the prompt holds the host's card of the table and the chat's
query_table asks the host one SQL query over every row. The host itself is tested in Rust
(host/crates/tables, host/crates/host/src/tables_route.rs); here its answers are fakes.
"""
import asyncio
import json
import os
import sys
import threading
import types
import unittest
from http.server import BaseHTTPRequestHandler, HTTPServer
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / 'scripts'))
import context_budget as cb  # noqa: E402
import earendel_tabular as tabular  # noqa: E402
import write_file_tool as tool  # noqa: E402

CARD = {'ok': True, 'tables': [{'name': 't', 'rows': 2_000_000}],
        'card_text': 'File movimenti.csv (CSV, separator ";").\nTable t: 2000000 rows. Columns:\n- "Importo" number'}


def not_queried(answer, *figures):
    """The answer of a table turn no query answered: kept, its figures named after it (A8, 0.6.0-rc.1)."""
    return f'{answer}\n\n_{tabular.unverified_note(list(figures), queried=False)}_'


class CardInThePrompt(unittest.TestCase):
    def setUp(self):
        self.asked = []

        def host(path, name, sql=None, limit=None):
            self.asked.append((path, name, sql))
            return CARD
        cb.HOST_TABLE = host

    def tearDown(self):
        cb.HOST_TABLE = None

    def inlet(self, name, original=None, content='Cliente;Importo\nAlfa;1,00'):
        record = {'status': 'completed', 'content': content, 'name': name, 'original': original, 'path': f'/uploads/f_{name}'}

        async def lookup(file_id):
            return record
        item = {'type': 'file', 'id': 'f', 'name': name}
        body = {'model': 'qwen3.6:35b-coding', 'files': [item], 'metadata': {'files': None},
                'messages': [{'role': 'user', 'content': 'quanto è scaduto oltre 90 giorni?'}]}
        body['metadata']['files'] = body['files']
        tables = []
        found = asyncio.run(cb.choose_file_context(body, lookup, 'quanto è scaduto oltre 90 giorni?', tables))
        return body, tables, found

    def test_a_big_csv_goes_as_the_hosts_card_with_full_context(self):
        body, tables, found = self.inlet('movimenti.csv', original=None)
        self.assertEqual(body['files'][0], {'type': 'text', 'name': 'movimenti.csv', 'content': CARD['card_text'], 'context': 'full', 'earendel_file_id': 'f'})
        self.assertIs(body['metadata']['files'][0], body['files'][0])
        self.assertEqual(found.get('cards', 0), 1)
        self.assertEqual(tables, [], 'no figures from the first megabytes of a big table')
        self.assertEqual(self.asked, [('/uploads/f_movimenti.csv', 'movimenti.csv', None)])
        self.assertIn('query_table', cb.QUERY_NOTE)

    def test_copies_of_one_upload_share_one_card_in_one_request(self):
        name = "ledger.xlsx"
        item = {"type": "file", "id": "ledger", "name": name}
        body = {"files": [dict(item)], "metadata": {"files": [dict(item)]}}

        async def lookup(file_id):
            return {"status": "completed", "name": name, "path": "/uploads/ledger.xlsx"}

        found = asyncio.run(cb.choose_file_context(body, lookup))
        self.assertEqual(body["files"], body["metadata"]["files"])
        self.assertEqual(body["files"][0]["content"], CARD["card_text"])
        self.assertEqual(found["cards"], 1)
        self.assertEqual(found["card_texts"], [CARD["card_text"]])
        self.assertEqual(len(self.asked), 1)

    def test_a_workbook_goes_as_the_hosts_card(self):
        body, _, found = self.inlet('registro.xlsx', content='Sheet: Fatture\nCliente\tImporto')
        self.assertEqual(body['files'][0]['content'], CARD['card_text'])
        self.assertEqual(found.get('cards', 0), 1)

    def test_a_small_csv_still_goes_whole_with_its_figures(self):
        text = 'Cliente;Importo\nAlfa;1,50\nBeta;2,25\n'
        body, tables, found = self.inlet('piccola.csv', original=text)
        self.assertEqual(body['files'][0], {'type': 'text', 'name': 'piccola.csv', 'content': text, 'context': 'full', 'earendel_file_id': 'f'})
        self.assertEqual(found.get('cards', 0), 0)
        self.assertEqual(tables[0]['totals']['Importo']['sum'], '3,75')
        self.assertEqual(self.asked, [])

    def test_without_the_host_a_big_csv_keeps_the_sample_path(self):
        cb.HOST_TABLE = lambda path, name, sql=None, limit=None: None
        text = 'Cliente;Importo\n' + ''.join(f'Cliente {i};{i},50\n' for i in range(3000))
        body, tables, found = self.inlet('grande.csv', original=text)
        self.assertEqual(found.get('cards', 0), 0)
        self.assertIn('A table of 3000 rows', body['files'][0]['content'])
        self.assertEqual(tables[0]['rows'], 3000)

    def test_a_text_document_is_not_a_table(self):
        body, _, found = self.inlet('note.txt', content='solo testo')
        self.assertEqual(found.get('cards', 0), 0)
        self.assertEqual(self.asked, [])


class QueryTool(unittest.TestCase):
    def setUp(self):
        self.calls, self.events = [], []
        files = [({'id': 'a', 'name': 'note.txt'}, types.SimpleNamespace(id='a', filename='note.txt', path='uploads/a_note.txt')),
                 ({'id': 'b', 'name': 'fatture.csv'}, types.SimpleNamespace(id='b', filename='fatture.csv', path='uploads/b_fatture.csv')),
                 ({'id': 'c', 'name': 'registro.xlsx'}, types.SimpleNamespace(id='c', filename='registro.xlsx', path='uploads/c_registro.xlsx'))]

        async def accessible(given, user, file_id=None):
            return files
        tool.ACCESSIBLE_FILES = accessible
        tool.STORED_PATH = lambda file: f'/data/{file.path}'

        def host(path, name, sql=None, limit=None):
            self.calls.append((path, name, sql, limit))
            if sql:
                return {'ok': True, 'sql': sql, 'columns': ['sum'], 'rows': [['1200.55']], 'row_count': 1, 'truncated': False}
            return {'ok': True, 'card_text': 'Table t: 3 rows', 'tables': []}
        tool.HOST_TABLE = host

    def tearDown(self):
        tool.ACCESSIBLE_FILES = tool.STORED_PATH = tool.HOST_TABLE = None

    def run_tool(self, **kwargs):
        async def emit(event):
            self.events.append(event)
        return json.loads(asyncio.run(tool.Tools().query_table(__files__=[], __user__={'id': 'u'}, __event_emitter__=emit, **kwargs)))

    def test_without_sql_the_card_of_the_first_table(self):
        result = self.run_tool()
        self.assertEqual(result, {'ok': True, 'card': 'Table t: 3 rows', 'file': 'fatture.csv', 'other_tables': ['registro.xlsx']})
        self.assertEqual(self.calls, [('/data/uploads/b_fatture.csv', 'fatture.csv', None, None)])
        self.assertEqual(self.events, [])

    def test_a_query_is_exact_and_shown_to_the_person(self):
        sql = 'SELECT sum("Importo") FROM fatture'
        result = self.run_tool(sql=f'  {sql} ', file='registro', limit=10)
        self.assertEqual(result['rows'], [['1200.55']])
        self.assertEqual(result['file'], 'registro.xlsx')
        self.assertEqual(self.calls, [('/data/uploads/c_registro.xlsx', 'registro.xlsx', sql, 10)])
        self.assertEqual(self.events[0]['data']['description'], f'Query su registro.xlsx: {sql}')

    def test_only_the_requested_table_is_queried(self):
        names = ['archive-orders.csv', 'orders.csv', 'sales.xlsx']
        async def accessible(given, user):
            return [({'name': name}, types.SimpleNamespace(filename=name, path=name)) for name in names]
        tool.ACCESSIBLE_FILES = accessible
        for missing in (None, '', 'unknown.csv', 'ive-orders.csv', 's'):
            with self.subTest(missing=missing):
                result = self.run_tool(sql='SELECT 1', file=missing)
                self.assertIn('error', result)
                self.assertEqual(result['available_tables'], names)
        self.assertEqual(self.calls, [])
        self.assertEqual(self.run_tool(sql='SELECT 1', file='ORDERS.CSV')['file'], 'orders.csv')
        self.assertEqual(self.run_tool(sql='SELECT 1', file='sale')['file'], 'sales.xlsx')

    def test_no_table_and_no_host_say_so(self):
        async def none(given, user, file_id=None):
            return []
        tool.ACCESSIBLE_FILES = none
        self.assertIn('Nessuna tabella', self.run_tool()['error'])
        self.setUp()
        tool.HOST_TABLE = lambda path, name, sql=None, limit=None: None
        self.assertIn('Non dare cifre', self.run_tool(sql='SELECT 1', file='fatture.csv')['error'])


class HostClient(unittest.TestCase):
    """earendel_tabular.host_table speaks to POST /earendel/tables with the local key."""

    def test_it_sends_the_path_and_the_key_and_reads_the_answer(self):
        seen = {}

        class Handler(BaseHTTPRequestHandler):
            def do_POST(self):
                seen['auth'] = self.headers.get('Authorization')
                seen['body'] = json.loads(self.rfile.read(int(self.headers['Content-Length'])))
                code = 403 if 'fuori' in seen['body']['path'] else 200
                payload = json.dumps({'ok': code == 200, 'rows': [['1']]}).encode()
                self.send_response(code)
                self.send_header('Content-Length', str(len(payload)))
                self.end_headers()
                self.wfile.write(payload)

            def log_message(self, *args):
                pass
        server = HTTPServer(('127.0.0.1', 0), Handler)
        threading.Thread(target=server.serve_forever, daemon=True).start()
        saved = {k: os.environ.get(k) for k in ('EARENDEL_TABLES_URL', 'EARENDEL_TABLES_KEY')}
        try:
            os.environ['EARENDEL_TABLES_URL'] = f'http://127.0.0.1:{server.server_port}/earendel/tables'
            os.environ['EARENDEL_TABLES_KEY'] = 'k' * 64
            answer = tabular.host_table('/u/f.csv', 'f.csv', 'SELECT 1', 5)
            self.assertEqual(answer, {'ok': True, 'rows': [['1']]})
            self.assertEqual(seen['auth'], 'Bearer ' + 'k' * 64)
            self.assertEqual(seen['body'], {'path': '/u/f.csv', 'name': 'f.csv', 'sql': 'SELECT 1', 'limit': 5})
            self.assertEqual(tabular.host_table('/fuori.csv')['ok'], False, 'a refusal is read, not raised')
            del os.environ['EARENDEL_TABLES_URL']
            self.assertIsNone(tabular.host_table('/u/f.csv'), 'no host (a chat in Docker): None')
        finally:
            server.shutdown()
            for k, v in saved.items():
                if v is None:
                    os.environ.pop(k, None)
                else:
                    os.environ[k] = v


if __name__ == '__main__':
    unittest.main()


class ToolsStillFindTheTable(unittest.TestCase):
    """Live final28h (15:31): the filter put the table's card in place of its file item, and Open
    WebUI's reader of the chat's files (_get_accessible_chat_files) keeps only items of type "file":
    six query_table calls and one search_document answered «no table attached» and Arc refused."""

    @staticmethod
    async def owui_accessible(files, user, file_id=None):
        # Open WebUI 0.11.4 tools/builtin.py: an item whose type is not "file" is skipped.
        found = []
        for item in files or []:
            if isinstance(item, dict) and item.get('type', 'file') == 'file' and item.get('id'):
                found.append(({**item, 'type': 'file'}, types.SimpleNamespace(id=item['id'], filename=item.get('name'), path=f"uploads/{item['id']}", data={})))
        return found

    def setUp(self):
        cb.HOST_TABLE = lambda path, name, sql=None, limit=None: CARD
        tool.ACCESSIBLE_FILES = self.owui_accessible
        tool.STORED_PATH = lambda file: f'/data/{file.path}'
        self.asked = []

        def host(path, name, sql=None, limit=None):
            self.asked.append((path, name, sql))
            return {'ok': True, 'sql': sql, 'columns': ['totale'], 'rows': [['1200.55']], 'row_count': 1, 'truncated': False}
        tool.HOST_TABLE = host

    def tearDown(self):
        cb.HOST_TABLE = None
        tool.ACCESSIBLE_FILES = tool.STORED_PATH = tool.HOST_TABLE = None

    def filtered_files(self, name, original=None):
        record = {'status': 'completed', 'content': 'Cliente;Importo', 'name': name, 'original': original, 'path': f'/uploads/f1_{name}'}

        async def lookup(file_id):
            return record
        item = {'type': 'file', 'id': 'f1', 'name': name}
        body = {'model': 'qwen3.6:35b-coding', 'files': [item], 'metadata': {'files': None},
                'messages': [{'role': 'user', 'content': 'quanto c\'è da incassare?'}]}
        body['metadata']['files'] = body['files']
        asyncio.run(cb.choose_file_context(body, lookup, 'quanto c\'è da incassare?', []))
        return body['metadata']['files']

    def test_query_table_finds_a_table_whose_card_is_in_the_prompt(self):
        files = self.filtered_files('scadenziario.csv')
        self.assertEqual(files[0]['content'], CARD['card_text'], 'the card is still what the model reads')
        result = json.loads(asyncio.run(tool.Tools().query_table(sql='SELECT sum("Importo") FROM t', __files__=files, __user__={'id': 'u'})))
        self.assertEqual(result.get('rows'), [['1200.55']], result)
        self.assertEqual(self.asked, [('/data/uploads/f1', 'scadenziario.csv', 'SELECT sum("Importo") FROM t')])

    def test_search_document_finds_a_sampled_table_too(self):
        cb.HOST_TABLE = lambda path, name, sql=None, limit=None: None
        text = 'Cliente;Importo\n' + ''.join(f'Cliente {i};{i},50\n' for i in range(3000))
        files = self.filtered_files('grande.csv', original=text)
        self.assertIn('A table of 3000 rows', files[0]['content'])
        tool.ORIGINAL_TEXT = lambda file: text
        try:
            result = json.loads(asyncio.run(tool.Tools().search_document(text='Importo', __files__=files, __user__={'id': 'u'})))
        finally:
            tool.ORIGINAL_TEXT = None
        self.assertNotIn('error', result, result)
        self.assertEqual(result['files'][0]['lines_found'], 3000)


class FigureGuard(unittest.TestCase):
    """earendel_tabular.guarded_answer: figures only from query results, the card or exact figures."""

    def test_figures_are_read_either_way_and_years_dates_and_counts_are_not_figures(self):
        found = tabular.figures_in('Totale 1.234.567,89 € (73538.96), 1,234.50 e 1.234; il 15/03/2026, nel 2026, il 35%, 5 clienti, 874 fatture, alle 10:30')
        self.assertEqual(found['1.234.567,89'], {tabular.Decimal('1234567.89')})
        self.assertEqual(found['1,234.50'], {tabular.Decimal('1234.50')})
        self.assertEqual(found['1.234'], {tabular.Decimal('1.234'), tabular.Decimal('1234')})
        self.assertIn('874', found)
        for not_figure in ('2026', '15/03/2026', '35', '5', '10:30'):
            self.assertNotIn(not_figure, found)

    def test_a_verified_answer_passes_an_invented_figure_is_named_and_no_query_means_no_figure(self):
        tabular.table_turn('g1', True)
        tabular.remember_figures('g1', '[["Alfa", "73538.96"], ["Beta", "1234567.89"]]', result=True)
        ok = 'Alfa ha 73.538,96 € e Beta circa 1.234.568 €.'
        self.assertEqual(tabular.guarded_answer('g1', ok), ok)
        self.assertIn('99.999,00', tabular.guarded_answer('g1', 'Gamma ha 99.999,00 €.').splitlines()[-1])
        tabular.table_turn('g2', True)
        tabular.remember_figures('g2', 'Table t: 874 rows')
        self.assertEqual(tabular.guarded_answer('g2', 'In totale 5.000,00 €.'), not_queried('In totale 5.000,00 €.', '5.000,00'))
        self.assertEqual(tabular.guarded_answer('g2', 'Ci sono 874 righe.'), 'Ci sono 874 righe.', 'a figure of the card')
        tabular.table_turn('g3', False)
        self.assertEqual(tabular.guarded_answer('g3', 'Costa 5.000 €.'), 'Costa 5.000 €.', 'no table this turn: untouched')


class TableTurnReminder(unittest.TestCase):
    """Live final28i: on follow-ups Heavy wrote totals without calling query_table; the reminder goes at
    the end of the person's own message, plain or multipart, once."""

    def test_the_reminder_ends_the_last_user_message_once(self):
        body = {'messages': [{'role': 'user', 'content': 'prima'}, {'role': 'assistant', 'content': 'ok'}, {'role': 'user', 'content': 'quanto?'}]}
        cb.remind_last_user(body, cb.TABLE_REMINDER)
        cb.remind_last_user(body, cb.TABLE_REMINDER)
        self.assertEqual(body['messages'][2]['content'], 'quanto?' + cb.TABLE_REMINDER)
        self.assertEqual(body['messages'][0]['content'], 'prima')
        parts = {'messages': [{'role': 'user', 'content': [{'type': 'image_url', 'image_url': {}}, {'type': 'text', 'text': 'e questo?'}]}]}
        cb.remind_last_user(parts, cb.TABLE_REMINDER)
        self.assertEqual(parts['messages'][0]['content'][1]['text'], 'e questo?' + cb.TABLE_REMINDER)
        self.assertNotIn('query', cb.TABLE_REMINDER.lower().replace('query_table', ''), 'generic words only')

    def test_the_guard_keeps_the_tool_calls_when_it_rewrites_an_answer(self):
        tabular.table_turn('keep', True)
        calls = [{'type': 'function_call', 'name': 'query_table', 'arguments': '{}'}, {'type': 'function_call_output', 'output': 'x'}]
        body = {'chat_id': 'keep', 'messages': [{'role': 'user', 'content': 'quanto?'},
                                                {'role': 'assistant', 'content': 'Sono 9.999,99 €.', 'output': calls + [{'type': 'message'}]}]}
        asyncio.run(cb.Filter().outlet(body, __user__={'id': 'u1'}))
        answer = body['messages'][1]
        self.assertEqual(answer['content'], not_queried('Sono 9.999,99 €.', '9.999,99'))
        self.assertEqual(answer['output'][:2], calls, 'the evidence stays')


class OutletKeepsTheAnswer(unittest.TestCase):
    """Live final28j: a saved table answer reopened as one line of pipes. The outlet passes an answer
    byte for byte; a note is only appended after it."""

    TABLE = ('Scaduto per agente:\n\n| Agente | Residuo |\n|---|---|\n| Rossi | 347.562.911,93 EUR |\n'
             '| Galli | 332.809.644,87 EUR |\n\n- prima riga\n- seconda riga\n')

    def outlet(self, chat_id, answer):
        body = {'chat_id': chat_id, 'messages': [{'role': 'user', 'content': 'per agente?'}, {'role': 'assistant', 'content': answer}]}
        asyncio.run(cb.Filter().outlet(body, __user__={'id': 'u1'}))
        return body['messages'][1]['content']

    def test_a_table_answer_passes_byte_for_byte(self):
        tabular.table_turn('bytes', True)
        tabular.remember_figures('bytes', '[["Rossi", "347562911.93"], ["Galli", "332809644.87"]]', result=True)
        self.assertEqual(self.outlet('bytes', self.TABLE), self.TABLE)
        self.assertEqual(self.outlet('no-table-chat', self.TABLE), self.TABLE)

    def test_a_note_is_only_appended(self):
        tabular.table_turn('noted', True)
        tabular.remember_figures('noted', '[["Rossi", "347562911.93"]]', result=True)
        out = self.outlet('noted', self.TABLE)
        self.assertTrue(out.startswith(self.TABLE), repr(out))
        self.assertIn('332.809.644,87', out[len(self.TABLE):])


class RowGuard(unittest.TestCase):
    """Live final28k: single invoices quoted as clients' totals over 90 days, a USD amount written with
    €, «scade lunedì 3 novembre» on a Tuesday. A figure is checked against the row it came from."""

    def setUp(self):
        self.chat = f'rows-{id(self)}'
        tabular.table_turn(self.chat, True)
        tabular.remember_figures(self.chat, 'x', result=True)
        tabular.remember_result(self.chat, 'SELECT "Cliente", "Residuo" FROM t WHERE "Ritardo" > 90 ORDER BY 2 DESC LIMIT 5', ['Cliente', 'Residuo'],
                                [['Tecno Srl', '73538.96'], ['Ritmo Srl', '55693.26'], ['Tecno Srl', '4090.00']])
        tabular.remember_result(self.chat, 'SELECT "Cliente", sum("Residuo") FROM t WHERE "Ritardo" > 90 GROUP BY 1', ['Cliente', 'sum'],
                                [['Tecno Srl', '77628.96'], ['Ritmo Srl', '63074.26']])
        tabular.remember_result(self.chat, "SELECT sum(\"Residuo\") FROM t WHERE \"Valuta\" = 'USD'", ['sum'], [['1650000.00']])

    def wrong(self, answer):
        return tabular.unverified(self.chat, answer)[1]

    def test_a_client_total_needs_a_grouped_row_with_that_client(self):
        self.assertEqual(self.wrong('Tecno Srl deve 73.538,96 € oltre 90 giorni.'), ['73.538,96'])
        self.assertEqual(self.wrong('Tecno Srl deve 77.628,96 € oltre 90 giorni.'), [])
        self.assertEqual(self.wrong('Ritmo Srl deve 77.628,96 €.'), ['77.628,96'], 'another client\'s figure')
        self.assertEqual(self.wrong('Ritmo Srl deve 55.693,26 € oltre 90 giorni.'), ['55.693,26'],
                         'one invoice quoted as a total while a grouping gives the client\'s total')
        self.assertEqual(self.wrong('La fattura più grande è di Tecno Srl, 73.538,96 €.'), [], 'a single invoice said as such')

    def test_an_items_own_row_supports_its_figure(self):
        """Live 2026-11-30 (item 12c): «There are 120 oak dowels in stock, and the linseed oil is on shelf
        C2.» got «these figures do not come from a query…: 120» although 120 is the Oak dowel row of the
        query shown above it. The plural «dowels» did not name the label, the figure was tied to «linseed
        oil» further on, and a row-level result never supported a labelled figure. A label that names one
        row of a row-level result is that row's own figure; written after the figure, the nearest label
        is its own."""
        chat = f'stock-{id(self)}'
        tabular.table_turn(chat, True)
        tabular.remember_figures(chat, 'x', result=True)
        tabular.remember_result(chat, 'SELECT "Item", "Shelf", "Quantity" FROM t', ['Item', 'Shelf', 'Quantity'],
                                [['Brass hinge', 'A3', '48'], ['Oak dowel', 'B1', '120'], ['Linseed oil', 'C2', '9'], ['Cabinet key', 'A1', '15']])
        wrong = lambda answer: tabular.unverified(chat, answer)[1]
        self.assertEqual(wrong('There are 120 oak dowels in stock, and the linseed oil is on shelf C2.'), [])
        self.assertEqual(wrong('The linseed oil is on shelf C2, and there are 120 oak dowels.'), [])
        self.assertEqual(wrong('Oak dowel: 120 in stock.'), [])
        self.assertEqual(wrong('There are 120 brass hinges in stock.'), ['120'], 'another item\'s figure')
        answer = 'There are 120 oak dowels in stock, and the linseed oil is on shelf C2.'
        self.assertEqual(tabular.guarded_answer(chat, answer), answer)
        # A result a LIMIT cut short may hide the item's other rows: no proof there.
        cut = f'stock-cut-{id(self)}'
        tabular.table_turn(cut, True)
        tabular.remember_figures(cut, 'x', result=True)
        tabular.remember_result(cut, 'SELECT "Item", "Quantity" FROM t LIMIT 2', ['Item', 'Quantity'], [['Oak dowel', '120'], ['Brass hinge', '48']])
        self.assertEqual(tabular.unverified(cut, 'There are 120 oak dowels in stock.')[1], ['120'])

    def test_the_currency_written_must_be_the_rows(self):
        self.assertEqual(self.wrong('Il residuo in dollari è di 1.650.000,00 €.'), ['1.650.000,00'])
        self.assertEqual(self.wrong('Il residuo in dollari è di 1.650.000,00 USD.'), [])

    def test_a_wrong_weekday_is_named(self):
        import datetime
        note = tabular.weekday_note('GGD Edizioni scade lunedì 3 novembre.', datetime.date(2026, 11, 3))
        self.assertIn('3 novembre 2026 è martedì, non lunedì', note)
        self.assertIsNone(tabular.weekday_note('Scade martedì 3 novembre.', datetime.date(2026, 11, 3)))

    def test_an_open_question_gets_the_query_per_figure_reminder(self):
        self.assertTrue(cb.OPEN_QUESTION.search('Dammi tre insight concreti su questo scadenziario'))
        self.assertFalse(cb.OPEN_QUESTION.search('Qual è il residuo totale in euro?'))
        self.assertIn('GROUP BY', cb.OPEN_REMINDER)


class TableTurnIsNotACalculation(unittest.TestCase):
    """Live H-008: a sum asked on a broken .xlsx got «Non ho un calcolo verificato…»: the calculation
    override replaced the table's own answer («Non riesco a preparare la tabella: …»)."""

    def test_a_table_turn_keeps_its_answer_on_a_calculation_question(self):
        question = 'Calcola la somma della colonna importo'
        answer = f'{cb.UNPREPARED_LINE}: il file non si apre come foglio di calcolo.'
        tabular.table_turn('broken-xlsx', True)
        body = {'chat_id': 'broken-xlsx', 'messages': [{'role': 'user', 'content': question}, {'role': 'assistant', 'content': answer}]}
        asyncio.run(cb.Filter().outlet(body, __user__={'id': 'u1'}))
        self.assertEqual(body['messages'][1]['content'], answer)
        # A sum the calculator verifies keeps the table's answer too.
        verified = 'Quanto fa 6 × 7?'
        self.assertEqual(cb.choose(verified).kind, 'calculation')
        body = {'chat_id': 'broken-xlsx', 'messages': [{'role': 'user', 'content': verified}, {'role': 'assistant', 'content': answer}]}
        asyncio.run(cb.Filter().outlet(body, __user__={'id': 'u1'}))
        self.assertEqual(body['messages'][1]['content'], answer)

    def test_without_a_verified_value_the_models_answer_stands(self):
        """Audit 2026-11-29: with no table, «Calcola la somma…» (nothing the calculator can work out) had its
        answer replaced by «Non ho un calcolo verificato…». Only a verified value replaces an answer."""
        for question in ('Calcola la somma della colonna importo', "Calcola l'area di un cerchio di raggio 5",
                         'Calculate the monthly payment on a 200,000 loan at 3% over 20 years'):
            plain = {'chat_id': 'no-table', 'messages': [{'role': 'user', 'content': question}, {'role': 'assistant', 'content': 'Sono 40.'}]}
            asyncio.run(cb.Filter().outlet(plain, __user__={'id': 'u1'}))
            self.assertEqual(plain['messages'][1]['content'], 'Sono 40.', question)
        wrong = {'chat_id': 'no-table', 'messages': [{'role': 'user', 'content': 'Quanto fa 6 × 7?'}, {'role': 'assistant', 'content': 'Fa 41.'}]}
        asyncio.run(cb.Filter().outlet(wrong, __user__={'id': 'u1'}))
        self.assertEqual(wrong['messages'][1]['content'], '42')


class DifferencesOfVerifiedFigures(unittest.TestCase):
    """Live csv 2026-12-05 (build 4d7cc3505): 4 runs in 9 ended «I could not query the attached table» although
    the three yearly totals were the exact ones; the answer also named how much one year differs from another
    («−97,94 € dal 2023 al 2024»). A difference of two verified figures is verified."""

    NOTE = ('- all rows: importo 6170,92 (120 rows)\n'
            '- by year of data: 2023: importo 2062,49 (40 rows); 2024: importo 2078,05 (40 rows); 2025: importo 2030,38 (40 rows)')

    def test_the_difference_of_two_listed_totals_passes(self):
        tabular.table_turn('diff-note', True)
        tabular.remember_figures('diff-note', self.NOTE)
        answer = ('| 2023 | **2.062,49 €** |\n| 2024 | **2.078,05 €** |\n| 2025 | **2.030,38 €** |\n\n'
                  'Nota: la spesa è rimasta quasi stabile tra 2023 e 2024 (+15,56 €), poi è scesa del 47,67 € nel 2025.')
        self.assertEqual(tabular.guarded_answer('diff-note', answer), answer)
        self.assertEqual(tabular.guarded_answer('diff-note', 'Il 2025 costa −32,11 € meno del 2023.'),
                         'Il 2025 costa −32,11 € meno del 2023.')

    def test_a_figure_no_two_totals_give_is_still_refused(self):
        tabular.table_turn('diff-wrong', True)
        tabular.remember_figures('diff-wrong', self.NOTE)
        self.assertEqual(tabular.guarded_answer('diff-wrong', 'Tra 2023 e 2024 la spesa sale di 16,56 €.'),
                         not_queried('Tra 2023 e 2024 la spesa sale di 16,56 €.', '16,56'))
        self.assertEqual(tabular.guarded_answer('diff-wrong', 'Nel 2024 hai speso 2.079,05 €.'), not_queried('Nel 2024 hai speso 2.079,05 €.', '2.079,05'))


class MeansFromVerifiedFigures(unittest.TestCase):
    """Live H-009: monthly means on a small CSV ended «Non sono riuscito a interrogare la tabella» with no
    query run. A mean is a verified sum over its verified row count; the figures note leads to query_table
    for a mean or a monthly figure it does not list."""

    def test_a_mean_from_a_listed_sum_and_its_rows_passes(self):
        tabular.table_turn('means-note', True)
        tabular.remember_figures('means-note', '- by year of Data: 2025: Importo 1234.50 (10 rows); 2026: Importo 300 (4 rows)')
        self.assertEqual(tabular.guarded_answer('means-note', 'Nel 2025 la media è 123,45 € per riga.'), 'Nel 2025 la media è 123,45 € per riga.')
        self.assertEqual(tabular.guarded_answer('means-note', 'Nel 2026 la media è 75 €.'), 'Nel 2026 la media è 75 €.')
        self.assertEqual(tabular.guarded_answer('means-note', 'La media è 999,99 €.'), not_queried('La media è 999,99 €.', '999,99'),
                         'an invented mean is still named')

    def test_a_mean_from_a_query_rows_sum_and_count_passes(self):
        tabular.table_turn('means-query', True)
        tabular.remember_figures('means-query', json.dumps([['2026-01', '1500.00', 12], ['2026-02', '900', 9]]), result=True)
        self.assertEqual(tabular.guarded_answer('means-query', 'A gennaio la media è 125,00 €, a febbraio 100,00 €.'),
                         'A gennaio la media è 125,00 €, a febbraio 100,00 €.')

    def test_the_figures_note_sends_means_and_months_to_query_table(self):
        note = cb.figures_note([{'columns': ['Importo'], 'rows': 3, 'totals': {'Importo': {'sum': '10'}}, 'groups': []}])
        self.assertIn('query_table', note)
        self.assertRegex(note, r'(?i)average|mean')
        self.assertRegex(note, r'(?i)month')
