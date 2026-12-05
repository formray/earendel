"""Which chat models get a photo directly, without the vision model's description.

Since 2026-11-29 Arc's Heavy (caller name `qwen3.6:35b-coding`) is Inkling 2 Mini, pinned in the
engine as a Hugging Face GGUF without its image projector (catalog.rs): a photo sent to it as an image
would reach a model that cannot read it. Until the projector is pinned, every chat level gets the
vision model's description (Light and Medium already did since 2026-11-25).
"""

import sys
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / 'scripts'))
import see_image_filter as f  # noqa: E402


class VisionChatModels(unittest.TestCase):
    def test_no_level_without_a_projector_gets_the_photo_directly(self):
        for level in ('qwen3.5:9b', 'qwen3.8:27b', 'qwen3.6:35b-coding'):
            self.assertNotIn(level, f.VISION_CHAT)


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
        f.describe = lambda images, question: self.calls.append(question) or 'Lumen Store, total 71.70 EUR'
        f._READINGS.clear()

    def tearDown(self):
        f.describe = self.original
        f._READINGS.clear()

    def run_inlet(self, body, **kw):
        import asyncio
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
        self.assertEqual(self.calls, ['What is the total?'], 'the follow-up reuses the first reading')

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
        f.describe = lambda images, question: 'Lumen Store, Order 4471, total 71.70 EUR'
        f._READINGS.clear()
        self.tab.TABLE_CHATS.pop('a8', None)

    def tearDown(self):
        f.describe = self.original
        f._READINGS.clear()
        self.tab.TABLE_CHATS.pop('a8', None)

    def test_the_readings_figures_pass_the_table_guard(self):
        import asyncio
        self.tab.table_turn('a8', True)  # context_budget's inlet runs first (Open WebUI sorts by id)
        asyncio.run(f.Filter().inlet({'model': 'qwen3.6:35b-coding', 'messages': [photo_turn('Order number?')]},
                                     __metadata__={'chat_id': 'a8'}))
        answer = 'The receipt is order 4471.'
        self.assertEqual(self.tab.guarded_answer('a8', answer), answer)

    def test_a_photo_alone_leaves_no_table_entry(self):
        import asyncio
        asyncio.run(f.Filter().inlet({'model': 'qwen3.6:35b-coding', 'messages': [photo_turn('Order number?')]},
                                     __metadata__={'chat_id': 'a8'}))
        self.assertNotIn('a8', self.tab.TABLE_CHATS)


if __name__ == '__main__':
    unittest.main()
