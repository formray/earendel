import os
os.environ.setdefault("EARENDEL_AGENT_OFF", "1")  # never reach a live model from tests
import asyncio
import hashlib
import json
from pathlib import Path
import sys
import tempfile
import time
import unittest
from unittest.mock import patch, AsyncMock, Mock
from types import ModuleType

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / 'scripts'))
import file_contract as contract
import reasoning
import write_file_tool as writer
from context_budget import Filter

PROCEDURE = 'Scalda 200 ml di acqua. Lascia il tè in infusione per tre minuti.'
PROMPT = 'generami un pdf con il procedimento spiegato prima e mettilo sul desktop'


def body(prompt=PROMPT):
    return {'id': 'reply', 'chat_id': 'chat', 'messages': [
        {'role': 'user', 'content': 'Come preparo il tè?'},
        {'role': 'assistant', 'content': PROCEDURE},
        {'role': 'user', 'content': prompt}]}


def proof_message():
    payload = writer.pdf_bytes(PROCEDURE)
    card = {'type': 'file', 'id': 'file-1', 'name': 'procedimento.pdf', 'size': len(payload),
            'content_type': 'application/pdf'}
    receipt = {'ok': True, 'operation': 'write_file', 'file': card,
               'sha256': hashlib.sha256(payload).hexdigest()}
    message = {'content': '', 'done': True, 'files': [card], 'output': [
        {'type': 'function_call', 'name': 'write_file', 'call_id': 'call', 'status': 'completed'},
        {'type': 'function_call_output', 'call_id': 'call', 'status': 'completed',
         'output': [{'type': 'input_text', 'text': json.dumps(receipt)}]}]}
    return message, payload, card


class IntentTests(unittest.TestCase):
    def test_action_variants_and_followup(self):
        for prompt in [PROMPT, 'Fammi un PDF con questi passaggi.', 'Puoi creare un PDF?',
                       'Vorrei un pdf del procedimento.', 'Converti il testo in PDF.',
                       'Puoi farmi un PDF?', 'Potresti crearmi un PDF?', 'Puoi generarmi un PDF?',
                       'Crea un PDF chiamato prova.pdf con queste istruzioni: versa 200 ml.',
                       'Create a PDF with the following instructions: wait three minutes.',
                       'Make a PDF with the procedure.', 'Export it as PDF.', 'Salvalo in pdf.']:
            with self.subTest(prompt=prompt):
                self.assertEqual(contract.requested_file(body(prompt))['suffix'], '.pdf')
        follow = body('Sì, crealo.')
        follow['messages'][1]['content'] = 'Posso creare un PDF del procedimento.'
        self.assertEqual(contract.requested_file(follow)['suffix'], '.pdf')
        self.assertIsNone(contract.requested_file(body('Sì.')))

    def test_output_format_is_not_taken_from_explicit_document_content(self):
        cases = [
            ('Crea un PDF chiamato formati.pdf con il testo: CSV e JSON.', '.pdf'),
            ('Crea un file TXT chiamato formati.txt contenente PDF CSV JSON.', '.txt'),
            ('Converti JSON in PDF con questo testo: file CSV.', '.pdf'),
            ('Create a PDF with the text: a JSON example.', '.pdf'),
            ('Create a TXT file containing a discussion of PDF.', '.txt'),
            ('Crea un JSON contenente una stringa sul formato PDF.', '.json'),
        ]
        for prompt, suffix in cases:
            with self.subTest(prompt=prompt):
                request = body(prompt)
                self.assertEqual(contract.requested_file(request)['suffix'], suffix)
                reasoning.apply_request(request)
                self.assertEqual(request['tool_ids'], ['write_file'])
                self.assertIn('estensione ' + suffix, request['messages'][0]['content'])

    def test_discussion_negation_quoted_and_existing_file_are_not_actions(self):
        for prompt in ['Come creare un PDF?', 'Spiegami come creare un PDF.', 'Non creare un PDF.',
                       'Non voglio un PDF, descrivilo qui.', 'How do I create a PDF?',
                       'Dammi istruzioni per creare un PDF.', 'Instructions to create a PDF.',
                       'Non creare un PDF con queste istruzioni.',
                       'Spiegami come creare un PDF con queste istruzioni.',
                       "Don't create a PDF.", 'Il PDF?', 'Leggi il PDF allegato.',
                       'Cosa significa "crea un PDF"?', 'Ripeti "crea un PDF".']:
            with self.subTest(prompt=prompt):
                request = body(prompt)
                request['files'] = [{'type': 'file', 'id': 'old', 'name': 'old.pdf'}]
                self.assertIsNone(contract.requested_file(request))

    def test_prose_and_old_attachment_cannot_complete_file_action(self):
        turn = {}
        reasoning.attach_decision(turn, body(), time.monotonic())
        answer = reasoning.resolution(turn, 'Ho creato il PDF sulla Scrivania.', True, time.monotonic())
        self.assertFalse(answer['accept'])
        self.assertTrue(answer['wait'])
        self.assertEqual(turn['kind'], 'tool')
        self.assertEqual(contract.receipts({'files': [{'id': 'old'}], 'output': []}), [])


class FileTests(unittest.IsolatedAsyncioTestCase):
    async def asyncSetUp(self):
        writer.WRITTEN.clear()
        writer.IN_FLIGHT.clear()

    async def test_unknown_mime_matches_stored_metadata_and_receipt(self):
        # Minimal registries omit Markdown on some Python installations. Exercise
        # the actual storage path, not a mocked store that hides its metadata.
        files = ModuleType('open_webui.models.files')
        files.FileForm = lambda **fields: fields
        files.Files = Mock(insert_new_file=AsyncMock(return_value=True))
        provider = ModuleType('open_webui.storage.provider')
        provider.Storage = Mock(upload_file=Mock(return_value=(b'', '/synthetic/nota.md')))
        with patch.dict(sys.modules, {'open_webui.models.files': files,
                                      'open_webui.storage.provider': provider}), \
                patch.object(writer.mimetypes, 'guess_type', return_value=(None, None)):
            receipt = json.loads(await writer.Tools().write_file(
                'nota.md', '# Titolo\n\nTesto.', __user__={'id': 'synthetic'},
                __metadata__={'message_id': 'synthetic-reply', 'earendel_file_contract': True}))
        stored = files.Files.insert_new_file.await_args.args[1]
        self.assertEqual(stored['meta']['content_type'], 'application/octet-stream')
        self.assertEqual(receipt['file']['content_type'], stored['meta']['content_type'])
        self.assertEqual(receipt['file']['size'], stored['meta']['size'])
        self.assertEqual(receipt['sha256'], hashlib.sha256('# Titolo\n\nTesto.'.encode()).hexdigest())

    async def test_stream_hides_claim_but_preserves_tool_call(self):
        event = {'choices': [{'delta': {'content': 'Salvato sul Desktop.', 'reasoning_content': 'done',
                  'tool_calls': [{'id': 'a'}]}, 'finish_reason': 'tool_calls'}]}
        result = await Filter().stream(event, __body__=body())
        self.assertNotIn('content', result['choices'][0]['delta'])
        self.assertEqual(result['choices'][0]['delta']['tool_calls'], [{'id': 'a'}])
        ordinary = {'choices': [{'delta': {'content': 'Un PDF è un documento.'}}]}
        self.assertEqual(await Filter().stream(ordinary, __body__=body('Spiega cosa è un PDF.')), ordinary)

    async def test_a_question_naming_the_attached_table_keeps_its_streamed_answer(self):
        """Live final27y (04:26, utenze-r093e.csv): Heavy wrote 104 tokens, then 82 when asked again, and
        the chat showed none: the stream filter judged «Dal file allegato utenze-r093e.csv: … Dammi i tre
        totali.» a request for a .csv file and dropped every word. Open WebUI hands stream() its
        form_data after the files step (`files` popped, the question wrapped in the sources), so the
        host's «chat» route no longer matched the text; the inlet's verdict on the original body holds."""
        question = 'Dal file allegato utenze-r093e.csv: quanto ho speso in totale per ogni anno? Dammi i tre totali.'
        item = {'type': 'file', 'id': '2b735723', 'name': 'utenze-r093e.csv',
                'file': {'id': '2b735723', 'filename': 'utenze-r093e.csv'}}
        route = {'route': 'chat', 'source': 'rule', 'figures': True,
                 'text_sha256': hashlib.sha256(question.encode()).hexdigest()}
        sent = {'model': 'qwen3.6:35b-coding', 'earendel_route': route, 'files': [item],
                'messages': [{'role': 'user', 'content': question}]}
        metadata = {'chat_id': 'chat', 'message_id': 'reply'}
        lookup = AsyncMock(return_value=None)
        with patch('context_budget.file_record', lookup):
            await Filter().inlet(sent, __metadata__=metadata)
        processed = {'model': 'qwen3.6:35b-coding', 'earendel_route': route, 'messages': [
            {'role': 'system', 'content': 'Arc.'},
            {'role': 'user', 'content': f'### Task:\nRispondi.\n<context>data;voce;importo</context>\n<user_query>{question}</user_query>'}]}
        answer = {'choices': [{'delta': {'content': '2023: 2.422,49 €'}}]}
        kept = await Filter().stream(json.loads(json.dumps(answer)), __body__=processed, __metadata__=metadata)
        self.assertEqual(kept, answer)
        # Without the host's route, naming the attached table is still no request for a file.
        alone = {'files': [item], 'messages': [{'role': 'user', 'content': question}]}
        self.assertIsNone(contract.requested_file(alone))
        for asked in ('Dal file allegato utenze-r093e.csv: salvami i totali per anno in un file Excel',
                      'Crea un file totali.csv con i totali per anno'):
            self.assertIsNotNone(contract.requested_file({'files': [item], 'messages': [{'role': 'user', 'content': asked}]}), asked)

    async def test_a_document_that_reads_like_a_project_does_not_erase_the_answer(self):
        """Audit 2026-11-29: the stream hook ran the keyword rules again on the request as Open WebUI
        rewrote it (the attached document's text wrapped around the question) and dropped every text
        delta when they said «project»; the request hook refused it outright. The inlet decides once,
        on the body the host sent, and both hooks keep that verdict."""
        question = 'Riassumi il documento allegato in tre righe.'
        item = {'type': 'file', 'id': 'doc1', 'name': 'appunti.txt', 'file': {'id': 'doc1', 'filename': 'appunti.txt'}}
        sent = {'model': 'qwen3.6:35b-coding', 'files': [item], 'messages': [{'role': 'user', 'content': question}]}
        metadata = {'chat_id': 'chat', 'message_id': 'reply'}
        with patch('context_budget.file_record', AsyncMock(return_value=None)):
            await Filter().inlet(sent, __metadata__=metadata)
        self.assertIs(metadata.get('earendel_developer'), False)
        document = "Scrivimi uno script Python che rinomina le foto per data e crea un'app con interfaccia."
        processed = {'model': 'qwen3.6:35b-coding', 'messages': [
            {'role': 'system', 'content': 'Arc.'},
            {'role': 'user', 'content': f'### Task:\nRispondi.\n<context>{document}</context>\n<user_query>{question}</user_query>'}]}
        answer = {'choices': [{'delta': {'content': 'Il documento descrive uno script.'}}]}
        kept = await Filter().stream(json.loads(json.dumps(answer)), __body__=processed, __metadata__=metadata)
        self.assertEqual(kept, answer)
        self.assertIs(await Filter().request(processed, __metadata__=metadata), processed)

    async def test_single_file_contract_retries_only_the_confirmed_write(self):
        meta = {'chat_id': 'chat', 'message_id': 'reply'}
        req = body('Create a text file named first.txt.')
        await Filter().inlet(req, __metadata__=meta)
        self.assertEqual(meta['earendel_file_contract']['operation'], 'write_file')
        writes, events = [], []
        async def store(name, payload, user):
            writes.append((name, payload))
            await asyncio.sleep(.01)
            return 'first-id'
        async def emit(event):
            events.append(event)
        async def call(name, text):
            return json.loads(await writer.Tools().write_file(
                name, text, __user__={'id': 'user'}, __metadata__=meta, __event_emitter__=emit))
        with patch.object(writer, 'store', store), patch.object(writer, 'earlier_file', AsyncMock(return_value=None)):
            first, same, other = await asyncio.gather(call('first.txt', 'first'), call('first.txt', 'first'), call('second.txt', 'second'))
            changed = await call('first.txt', 'changed')
            renamed = await call('renamed.txt', 'first')
            retry = await call('first.txt', 'first')
        self.assertEqual(first, same)
        self.assertEqual(first, retry)
        self.assertEqual(writes, [('first.txt', b'first')])
        self.assertEqual(len(events), 1)
        self.assertEqual(first['sha256'], hashlib.sha256(writes[0][1]).hexdigest())
        for conflict in [other, changed, renamed]:
            self.assertIs(conflict['ok'], False)
            self.assertEqual(conflict['refused'], 'file_conflict')
            self.assertNotIn('file', conflict)
            self.assertEqual(conflict['confirmed'], {'file': first['file'], 'sha256': first['sha256']})

    async def test_writer_handoff_only_after_explicit_model_call_for_this_local_file_turn(self):
        tool = writer.Tools()
        meta = {'chat_id': 'c', 'message_id': 'm', 'earendel_file_route': True,
                'earendel_file_contract': {'operation':'write_file','suffix':'.txt'}}
        saved = {'type':'function','function':{'name':'continue_in_workspace','parameters':{'type':'object','properties':{}}}}
        whole = [{'type':'function','function':{'name':'write_file'}}, saved]
        meta['tools'] = {s['function']['name']:{'tool_id':'write_file','spec':s['function']} for s in whole}
        request = {'tools': whole, 'model':'qwen3.6:35b-coding'}
        meta['earendel_developer'] = False
        await Filter().request(request, __metadata__=meta)
        self.assertEqual([x['function']['name'] for x in request['tools']], ['write_file'])
        self.assertFalse(json.loads(await tool.continue_in_workspace(__metadata__=meta))['ok'])
        failed = json.loads(await tool.write_file('example.zip','data',__user__={'id':'u'},__metadata__=meta))
        self.assertEqual(failed['refused'], 'format')
        chat_request = {'tools': whole, 'model': request['model']}
        await Filter().request(chat_request, __metadata__={**meta, 'earendel_file_route': False})
        self.assertEqual([x['function']['name'] for x in chat_request['tools']], ['write_file'])
        await Filter().request(request, __metadata__=meta)
        self.assertEqual(request['tools'], whole)
        self.assertFalse(json.loads(await tool.continue_in_workspace(__metadata__={**meta,'message_id':'another'}))['ok'])
        receipt = json.loads(await tool.continue_in_workspace(__metadata__=meta))
        self.assertEqual(receipt, {'ok':True,'operation':'continue_in_workspace','previous_refusal':'format','chat_id':'c','message_id':'m'})
        await Filter().request(request, __metadata__=meta)
        self.assertNotIn('tools', request)
        cloud = {'tools':whole,'model':'cloud/provider/chosen'}
        await Filter().request(cloud, __metadata__=meta)
        self.assertEqual([x['function']['name'] for x in cloud['tools']],['write_file'])

    async def test_identical_document_retries_reuse_the_bytes_actually_rendered(self):
        meta = {'chat_id': 'chat', 'message_id': 'reply'}
        await Filter().inlet(body(), __metadata__=meta)
        self.assertEqual(meta['earendel_file_contract']['suffix'], '.pdf')
        store = AsyncMock(return_value='confirmed')
        with patch.object(writer, 'prepare', side_effect=[('guide.pdf', b'first render'), AssertionError('rendered twice')]), \
                patch.object(writer, 'earlier_file', AsyncMock(return_value=None)), patch.object(writer, 'store', store):
            async def write():
                return await writer.Tools().write_file('guide.pdf', PROCEDURE, __user__={'id': 'user'}, __metadata__=meta)
            first, retry = await write(), await write()
        self.assertEqual(first, retry)
        self.assertEqual(json.loads(retry)['sha256'], hashlib.sha256(b'first render').hexdigest())
        store.assert_awaited_once_with('guide.pdf', b'first render', {'id': 'user'})

    async def test_uncontracted_distinct_writes_keep_their_own_receipts(self):
        meta = {'chat_id': 'chat', 'message_id': 'reply', 'earendel_file_contract': None}
        store = AsyncMock(side_effect=['one', 'two'])
        with patch.object(writer, 'earlier_file', AsyncMock(return_value=None)), patch.object(writer, 'store', store):
            for name, file_id in [('one.py', 'one'), ('two.py', 'two')]:
                receipt = json.loads(await writer.Tools().write_file(name, name, __user__={'id': 'user'}, __metadata__=meta))
                self.assertEqual((receipt['file']['name'], receipt['file']['id']), (name, file_id))
                self.assertEqual(receipt['sha256'], hashlib.sha256(name.encode()).hexdigest())
        self.assertEqual(store.await_count, 2)

    async def test_failed_store_and_cancel_can_retry(self):
        kw = {'__user__': {'id': 'user'}, '__metadata__': {'message_id': 'reply'}}
        async def fail(*args):
            raise OSError('fixture failure')
        with patch.object(writer, 'store', fail):
            result = await writer.Tools().write_file('a.pdf', PROCEDURE, **kw)
        self.assertIn('non è riuscito', result)
        self.assertFalse(writer.IN_FLIGHT)
        async def block(*args):
            await asyncio.sleep(30)
        with patch.object(writer, 'store', block):
            pending = asyncio.create_task(writer.Tools().write_file('a.pdf', PROCEDURE, **kw))
            await asyncio.sleep(0)
            pending.cancel()
            with self.assertRaises(asyncio.CancelledError):
                await pending
        self.assertFalse(writer.IN_FLIGHT)
        async def ok(*args): return 'recovered'
        with patch.object(writer, 'store', ok):
            self.assertTrue(json.loads(await writer.Tools().write_file('a.pdf', PROCEDURE, **kw))['ok'])

    async def test_failed_attachment_event_reuses_stored_file(self):
        async def store(*args): return 'existing'
        async def emit(event): raise OSError('disconnected window')
        kw = {'__user__': {'id': 'user'}, '__metadata__': {'message_id': 'reply', 'earendel_file_contract': True}}
        with patch.object(writer, 'store', store) as storage:
            with self.assertRaises(OSError):
                await writer.Tools().write_file('a.pdf', PROCEDURE, __event_emitter__=emit, **kw)
            refusal = json.loads(await writer.Tools().write_file('retry.pdf', PROCEDURE, **kw))
            self.assertEqual(refusal['refused'], 'file_conflict')
            result = json.loads(await writer.Tools().write_file('a.pdf', PROCEDURE, **kw))
        self.assertEqual(result['file']['id'], 'existing')
        self.assertEqual(result['file']['name'], 'a.pdf')

def conversation(*turns):
    """A chat as the model reads it: the person's turns and Arc's answers in between."""
    messages = []
    for index, text in enumerate(turns):
        messages.append({'role': 'user', 'content': text})
        if index < len(turns) - 1:
            messages.append({'role': 'assistant', 'content': 'Ecco una bozza della presentazione.'})
    return messages


SITE_TEXT = 'EARENDEL\nLa stella più lontana. La mente più vicina.\nArc sul tuo Mac — un assistente locale.\n\n1. Cos\'è Earendel\nArc scrive codice.'


class OrdinaryFileRequestTests(unittest.IsolatedAsyncioTestCase):
    """Live 2026-11-29 (chat 37c30017): asked in ordinary words for a PDF built from earendel.io, the
    model fetched the page and called write_file three times; each call was refused («this turn does
    not ask for an explicit creation») because the router was unavailable and the keyword rules did not
    know «scrivi», «scrivermi» or «farlo»."""

    async def asyncSetUp(self):
        writer.WRITTEN.clear()
        writer.IN_FLIGHT.clear()

    # The person's own words that night, then the same kind of request in English and for other formats.
    CASES = [
        (conversation('mi scrivi un pdf con una presentazione carina di questo progetto earendel? cercalo sul web se non riesci a sapere in che contesto sei',
                      'earendel.io dovresti consultare e scrivermi ora il pdf'), 'Earendel-presentazione.pdf'),
        (conversation('mi scrivi un pdf con una presentazione carina di questo progetto earendel?',
                      'earendel.io dovresti consultare e scrivermi ora il pdf', 'hey puoi scrivermelo tu il pdf?',
                      'ce la fai o no a farlo un pdf?'), 'Earendel-presentazione.pdf'),
        (conversation('Could you put together a nice PDF presentation of earendel.io for me?'), 'earendel.pdf'),
        (conversation('Read earendel.io and turn it into a Word document'), 'earendel.docx'),
        (conversation('mi metti in un foglio Excel i modelli che trovi su earendel.io?'), 'modelli.xlsx'),
        (conversation('Summarise what we said in a text file'), 'summary.txt'),
        (conversation('Riassumi quello che ci siamo detti.', 'ok, adesso me lo dai come documento da scaricare?'), 'riassunto.md'),
    ]

    async def test_a_file_asked_in_ordinary_words_is_created_whatever_the_inlet_decided(self):
        stored = []
        async def store(name, data, user):
            stored.append(name)
            return 'file-' + str(len(stored))
        for messages, name in self.CASES:
            for contract_value in (None, False):
                with self.subTest(request=messages[-1]['content'], contract=contract_value):
                    writer.WRITTEN.clear()
                    meta = {'message_id': 'reply-' + name, 'chat_id': 'chat', 'earendel_file_contract': contract_value}
                    with patch.object(writer, 'store', store):
                        result = await writer.Tools().write_file(name, SITE_TEXT, __user__={'id': 'user'},
                                                                 __metadata__=meta, __messages__=messages)
                    self.assertTrue(json.loads(result)['ok'], result)
                    self.assertEqual(stored[-1], name)

    async def test_a_routed_file_turn_keeps_its_tool_after_the_inlet_reminds_the_language(self):
        """Live test 2026-11-30, item 20 in its own chat (defect 18): «Write an SQL file that creates the tables
        of a small library database…» was routed file, yet the model called no tool twice and the chat said
        «none was saved». The inlet appended the language reminder to the person's message, so the host's route
        (bound to the text as sent) no longer matched, and apply_request read the keywords: a project. The model
        got no write_file and the project's input help instead of the file instruction."""
        for language in ('en', 'it'):
            for text in ('Write an SQL file that creates the tables of a small library database (books, members, '
                         'loans) and inserts a few sample rows.',
                         'Scrivi un file SQL che crea le tabelle di un piccolo database di una biblioteca e inserisce qualche riga.'):
                with self.subTest(language=language, text=text), patch.dict(os.environ, {'EARENDEL_LANGUAGE': language}):
                    route = {'route': 'file', 'source': 'model', 'file_format': '',
                             'text_sha256': hashlib.sha256(text.encode()).hexdigest()}
                    sent = {'model': 'qwen3.6:35b-coding', 'earendel_route': route, 'tool_ids': ['write_file'],
                            'messages': [{'role': 'user', 'content': text}]}
                    metadata = {'chat_id': 'chat', 'message_id': 'reply'}
                    with patch('context_budget.file_record', AsyncMock(return_value=None)):
                        await Filter().inlet(sent, __metadata__=metadata)
                    self.assertNotEqual(sent['messages'][-1]['content'], text, 'the language reminder is added')
                    self.assertEqual(sent['tool_ids'], ['write_file'])
                    self.assertIn('write_file', sent['messages'][0]['content'])
                    self.assertNotIn('runtime', sent['messages'][0]['content'])

    def test_the_inlet_reads_these_requests_as_no_file_when_the_router_said_chat_or_was_silent(self):
        """Why the refusal came: the contract the inlet stores is None for these wordings. The writer
        must not depend on it for an ordinary file."""
        for messages, _name in self.CASES[:2]:
            current = messages[-1]['content']
            routed = {'messages': messages, 'earendel_route': {'route': 'chat',
                      'text_sha256': hashlib.sha256(current.encode()).hexdigest()}}
            with self.subTest(request=current):
                self.assertIsNone(contract.requested_file(routed))

    def test_a_rule_routed_document_keeps_its_format_or_falls_back_to_text(self):
        """The host's document rule routes «fammi una presentazione PowerPoint» as file/pptx (a format
        the classifier's create_file list does not hold) and «me lo dai come documento» as file/''."""
        for text, file_format, suffix in [('fammi una presentazione PowerPoint su Earendel', 'pptx', '.pptx'),
                                          ('me lo dai come documento da scaricare?', '', '.txt')]:
            routed = {'messages': [{'role': 'user', 'content': text}], 'earendel_route': {
                'route': 'file', 'file_format': file_format, 'text_sha256': hashlib.sha256(text.encode()).hexdigest()}}
            with self.subTest(text=text):
                self.assertEqual(contract.requested_file(routed)['suffix'], suffix)

    def test_a_file_made_from_a_web_page_keeps_the_web_tools(self):
        """Tonight's request is one thing: read the page, make the file. The file turn keeps web_search
        (Open WebUI's fetch_url and search_web) and says to read first; other file turns keep it off."""
        def routed(text):
            return {'messages': [{'role': 'user', 'content': text}], 'features': {'web_search': False, 'memory': True},
                    'earendel_route': {'route': 'file', 'file_format': 'pdf',
                                       'text_sha256': hashlib.sha256(text.encode()).hexdigest()}}
        for language in ('it', 'en'):
            with patch.dict(os.environ, {'EARENDEL_LANGUAGE': language}):
                for text in ('earendel.io dovresti consultare e scrivermi ora il pdf',
                             'mi scrivi un pdf con una presentazione carina di questo progetto earendel? cercalo sul web',
                             'Make a PDF presentation from https://example.org/guide',
                             'Read the website and turn it into a Word document'):
                    with self.subTest(language=language, text=text):
                        request = routed(text)
                        reasoning.apply_request(request)
                        self.assertEqual(request['tool_ids'], ['write_file'])
                        self.assertEqual(request['features'], {'web_search': True, 'memory': False})
                        self.assertIn('fetch_url', request['messages'][0]['content'])
                for text in ('Make a PDF of the procedure we discussed', 'fammi un pdf con il procedimento', 'Save it as report.pdf'):
                    with self.subTest(language=language, text=text):
                        request = routed(text)
                        reasoning.apply_request(request)
                        self.assertEqual(request['features'], {'web_search': False, 'memory': False})
                        self.assertNotIn('fetch_url', request['messages'][0]['content'])

    async def test_no_refusal_tells_the_person_to_ask_again_in_a_new_turn(self):
        source = Path(writer.__file__).read_text(encoding='utf-8')
        for words in ('nuovo turno', 'new turn', 'explicit creation', 'creazione esplicita'):
            self.assertNotIn(words, source)


if __name__ == '__main__': unittest.main()
