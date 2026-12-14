"""Which model reads a photo in the Open WebUI chat.

Since 2026-12-11 (founder) every chat level loads its own image projector (engine catalog.rs) and gets the photo
itself, on its message, in the request that answers (rule b); there is no images model (until then qwen3-vl:8b
described every photo). A model that does not read pictures (a cloud model, a Workspace model, a level whose
projector has not arrived) has the photo read first by Arc Light on the Mac, and gets the reading as words. Beside
a table the photo is still read first, so the table guard knows its figures.
"""

import sys
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / 'scripts'))
import see_image_filter as f  # noqa: E402


def listing(*seeing):
    """The engine's /api/tags, with `seeing` listed with their projector on disk."""
    import json
    models = [{'name': n, 'earendel_vision': True} if n in seeing else {'name': n} for n in ('qwen3.5:9b', 'qwen3.8:27b', 'qwen3.6:35b-coding')]
    return json.dumps({'models': models}).encode()


class Engine:
    """urlopen answering /api/tags with `tags`; any other request is a failure of the test."""

    def __init__(self, tags):
        self.tags, self.asked = tags, []

    def __enter__(self):
        self.saved = f.urllib.request.urlopen, f.OLLAMA_URL
        f.OLLAMA_URL = 'http://127.0.0.1:9'
        f.urllib.request.urlopen = self.open
        return self

    def __exit__(self, *a):
        f.urllib.request.urlopen, f.OLLAMA_URL = self.saved
        return False

    def open(self, request, timeout=None):
        url = getattr(request, 'full_url', request)
        self.asked.append(url)
        assert url.endswith('/api/tags'), url
        tags = self.tags

        class Reply:
            def __enter__(self):
                return self

            def __exit__(self, *a):
                return False

            def read(self):
                return tags
        return Reply()


class VisionChatModels(unittest.TestCase):
    def setUp(self):
        self.calls = []
        self.original = f.describe
        f.describe = lambda images, question, model: self.calls.append(model) or 'A sign.'
        f._READINGS.clear()

    def tearDown(self):
        f.describe = self.original
        f._READINGS.clear()

    def run_inlet(self, model):
        import asyncio
        return asyncio.run(f.Filter().inlet({'model': model, 'messages': [photo_turn('What does it say?')]}))

    def test_a_level_that_reads_pictures_gets_the_photo_itself(self):
        with Engine(listing('qwen3.5:9b', 'qwen3.6:35b-coding')):
            body = self.run_inlet('qwen3.6:35b-coding')
        self.assertEqual(f.collect_images(body['messages'][0]), ['QUJD'], 'the photo stays on its message')
        self.assertFalse(f.read_already(body['messages'][0]))
        self.assertEqual(self.calls, [], 'nothing is asked before the answer')

    def test_any_other_model_gets_arc_lights_reading(self):
        for model in ('qwen3.8:27b', 'cloud/anthropic/claude-sonnet-5-5', 'arc-my-helper'):
            f._READINGS.clear()
            with Engine(listing('qwen3.5:9b', 'qwen3.6:35b-coding')):
                body = self.run_inlet(model)
            self.assertFalse(f.collect_images(body['messages'][0]), model)
            self.assertTrue(f.read_already(body['messages'][0]), model)
        self.assertEqual(self.calls, ['qwen3.5:9b'] * 3)

    def test_the_request_names_the_reader_and_keeps_the_loaded_level_as_it_is(self):
        sent = []

        class Reply:
            def __enter__(self):
                return self

            def __exit__(self, *a):
                return False

            def __init__(self, data):
                self.data = data

            def read(self):
                return self.data

        def urlopen(request, timeout=None):
            sent.append(request)
            if getattr(request, 'full_url', request).endswith('/api/tags'):
                return Reply(listing('qwen3.6:35b-coding'))
            return Reply(b'{"message": {"content": "A sign."}}')

        original, url = f.urllib.request.urlopen, f.OLLAMA_URL
        f.OLLAMA_URL = 'http://127.0.0.1:9'
        f.urllib.request.urlopen = urlopen
        try:
            self.assertEqual(self.original(['QUJD'], 'What?', 'qwen3.6:35b-coding'), 'A sign.')
        finally:
            f.urllib.request.urlopen, f.OLLAMA_URL = original, url
        import json
        body = json.loads(next(r for r in sent if getattr(r, 'data', None)).data)
        self.assertEqual(body['model'], 'qwen3.6:35b-coding')
        self.assertNotIn('keep_alive', body)
        self.assertNotIn('num_ctx', body.get('options', {}))


class NoProjectorYet(unittest.TestCase):
    """An install from before 2026-12-11, offline: no level is listed with `earendel_vision` (no projector on disk
    yet). Nobody is asked (the engine's «not yet» would pass for the reading), nothing is kept, and the chat says
    that reading photos needs the level's picture module, with its size, and that it downloads once there is a
    network (founder, 2026-12-11: no other model stands in)."""

    def test_a_level_listed_without_its_projector_is_not_asked(self):
        asked = []

        class Reply:
            def __init__(self, data):
                self.data = data

            def __enter__(self):
                return self

            def __exit__(self, *a):
                return False

            def read(self):
                return self.data

        def urlopen(request, timeout=None):
            url = getattr(request, 'full_url', request)
            asked.append(url)
            if url.endswith('/earendel/downloads'):
                return Reply(b'{"models": [{"name": "qwen3.6:35b-coding", "title": "Qwen4 35B-A3B", "projector_bytes": 614194208}]}')
            return Reply(b'{"models": [{"name": "qwen3.6:35b-coding"}, {"name": "qwen3.5:9b"}]}')

        original, url = f.urllib.request.urlopen, f.OLLAMA_URL
        f.urllib.request.urlopen, f.OLLAMA_URL = urlopen, 'http://127.0.0.1:9'
        f._READINGS.clear()
        try:
            said, how = f.reading(['QUJD'], 'What?', 'qwen3.5:9b', waited='qwen3.6:35b-coding')
        finally:
            f.urllib.request.urlopen, f.OLLAMA_URL = original, url
        self.assertEqual(how, 'errore')
        self.assertIn('Qwen4 35B-A3B (614 MB)', said)
        self.assertEqual(asked, ['http://127.0.0.1:9/api/tags', 'http://127.0.0.1:9/earendel/downloads'], 'no /api/chat')
        self.assertEqual(f._READINGS, {})


class OllamaEngine(unittest.TestCase):
    """The Ollama engine chosen (model-engine.json): nothing lists `earendel_vision` and Ollama has no downloads
    page. The chat says photos are not read with it, never «downloads once there is a network»."""

    def test_the_ollama_engine_says_photos_are_not_read(self):
        class Reply:
            def __init__(self, data):
                self.data = data

            def __enter__(self):
                return self

            def __exit__(self, *a):
                return False

            def read(self):
                return self.data

        def urlopen(request, timeout=None):
            url = getattr(request, 'full_url', request)
            if url.endswith('/earendel/downloads'):
                raise f.urllib.error.HTTPError(url, 404, 'Not Found', {}, None)
            return Reply(b'{"models": [{"name": "qwen3.6:35b-coding"}, {"name": "qwen3.5:9b"}]}')

        original, url = f.urllib.request.urlopen, f.OLLAMA_URL
        f.urllib.request.urlopen, f.OLLAMA_URL = urlopen, 'http://127.0.0.1:9'
        f._READINGS.clear()
        try:
            said, how = f.reading(['QUJD'], 'What?', 'qwen3.5:9b', waited='qwen3.6:35b-coding')
        finally:
            f.urllib.request.urlopen, f.OLLAMA_URL = original, url
        self.assertEqual((said, how), (f.say(f.FAILURES['ollama_motore']), 'errore'))


PIXEL = 'data:image/png;base64,QUJD'


def photo_turn(question):
    return {'role': 'user', 'content': [{'type': 'text', 'text': question},
                                        {'type': 'image_url', 'image_url': {'url': PIXEL}}]}


class FollowUps(unittest.TestCase):
    """A question after a photo: Open WebUI sends the earlier turn again with its photo and without the
    reading, which lived only in that request. Sent as it was, Inkling 2 Mini answered HTTP 500 «image
    input is not supported» (gate A3 on the 0.5.0 candidate, 2026-12-05)."""

    def setUp(self):
        self.calls = []
        self.original = f.describe
        f.describe = lambda images, question, model: self.calls.append((question, model)) or 'Lumen Store, total 71.70 EUR'
        f._READINGS.clear()

    def tearDown(self):
        f.describe = self.original
        f._READINGS.clear()

    def run_inlet(self, body, **kw):
        import asyncio
        with Engine(listing('qwen3.5:9b')):
            return asyncio.run(f.Filter().inlet(body, **kw))

    def test_an_earlier_photo_reaches_the_model_as_its_reading(self):
        first = self.run_inlet({'model': 'qwen3.6:35b-coding', 'messages': [photo_turn('What is the total?')]})
        self.assertIn('71.70', f.text_of(first['messages'][0]))
        again = self.run_inlet({'model': 'qwen3.6:35b-coding', 'messages': [
            photo_turn('What is the total?'),
            {'role': 'assistant', 'content': 'The total is 71.70 EUR.'},
            {'role': 'user', 'content': 'And the bulbs?'}]})
        earlier = again['messages'][0]
        self.assertFalse(f.collect_images(earlier))
        self.assertIn('71.70', f.text_of(earlier))
        self.assertEqual(self.calls, [('What is the total?', 'qwen3.5:9b')], 'the follow-up reuses the first reading')

    def test_a_continuation_gets_the_reading_too(self):
        body = self.run_inlet({'model': 'qwen3.6:35b-coding', 'messages': [photo_turn('che testo c\'è?')]},
                              __metadata__={'assistant_message_id': 'already'})
        self.assertFalse(f.collect_images(body['messages'][0]))
        self.assertTrue(f.read_already(body['messages'][0]))


class PhotoBesideATable(unittest.TestCase):
    """A photo and a table in one message: the table guard kept the answer to figures from queries and
    replaced it whole when one came from the photo (gate A8 on the 0.5.0 candidate, 2026-12-05: the
    receipt's order number 4471). A figure the photo's reading gives may be quoted too."""

    def setUp(self):
        import earendel_tabular
        self.tab = earendel_tabular
        self.original = f.describe
        f.describe = lambda images, question, model: 'Lumen Store, Order 4471, total 71.70 EUR'
        f._READINGS.clear()
        self.tab.TABLE_CHATS.pop('a8', None)

    def tearDown(self):
        f.describe = self.original
        f._READINGS.clear()
        self.tab.TABLE_CHATS.pop('a8', None)

    def test_the_readings_figures_pass_the_table_guard(self):
        import asyncio
        self.tab.table_turn('a8', True)  # context_budget's inlet runs first (Open WebUI sorts by id)
        with Engine(listing('qwen3.6:35b-coding')):
            body = asyncio.run(f.Filter().inlet({'model': 'qwen3.6:35b-coding', 'messages': [photo_turn('Order number?')]},
                                                __metadata__={'chat_id': 'a8'}))
        self.assertTrue(f.read_already(body['messages'][0]), 'beside a table the photo is read first, by the level itself')
        answer = 'The receipt is order 4471.'
        self.assertEqual(self.tab.guarded_answer('a8', answer), answer)

    def test_a_photo_alone_leaves_no_table_entry(self):
        import asyncio
        with Engine(listing()):
            asyncio.run(f.Filter().inlet({'model': 'qwen3.6:35b-coding', 'messages': [photo_turn('Order number?')]},
                                         __metadata__={'chat_id': 'a8'}))
        self.assertNotIn('a8', self.tab.TABLE_CHATS)


if __name__ == '__main__':
    unittest.main()
