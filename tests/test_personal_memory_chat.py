"""Memoria in the chat: the profile the host saves (host/crates/host/src/personal_memory.rs, which has
its own tests) is read by the chat's filter and put in the system message after today's date, so it
reaches every chat turn and both calls of a turn with a tool, and changes the prompt only when the
person changes the profile. Each Open WebUI user reads only their own file; a model outside this Mac
gets it only with the person's cloud switch on. Docker's chat has no folder: nothing changes there.
"""
import asyncio
import hashlib
import json
import os
import re
import sys
import tempfile
import unittest
from datetime import datetime
from pathlib import Path
from unittest import mock
from zoneinfo import ZoneInfo

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / 'scripts'))
import context_budget as budget  # noqa: E402

NOW = datetime(2026, 10, 30, 10, 17, tzinfo=ZoneInfo('Europe/Rome'))
PROFILE = 'Cosa la persona ha chiesto di ricordare di sé (Memoria, scritto da lei):\n- lavoro con Rust e Swift'


USER = 'b5f1c0de-user'


def system_of(body, user=USER):
    budget.arc_system(body, NOW, 'Europe/Rome', user=user)
    return body['messages'][0]['content']


class MemoryInTheChat(unittest.TestCase):
    def setUp(self):
        self.dir = tempfile.TemporaryDirectory()
        key = hashlib.sha256(USER.encode()).hexdigest()[:24]
        self.file = Path(self.dir.name) / f'{key}.json'
        self.env = mock.patch.dict(os.environ, {'EARENDEL_PERSONAL_MEMORY': self.dir.name})
        self.env.start()

    def tearDown(self):
        self.env.stop()
        self.dir.cleanup()

    def body(self, model='qwen3.6:35b-coding'):
        return {'model': model, 'messages': [{'role': 'user', 'content': 'che linguaggio uso?'}]}

    def test_the_saved_profile_follows_the_date_line(self):
        self.file.write_text(json.dumps({'version': 1, 'entries': [], 'prompt': PROFILE}))
        system = system_of(self.body())
        self.assertTrue(system.endswith(PROFILE), system)
        self.assertLess(system.index(budget.today_line(NOW, 'Europe/Rome')), system.index(PROFILE))

    def test_opt_out_does_not_read_the_profile_or_forward_the_switch(self):
        self.file.write_text(json.dumps({'prompt': PROFILE, 'cloud': True}))
        for model in ('qwen3.6:35b-coding', 'cloud/chatgpt/test'):
            body = self.body(model)
            body['earendel_personal_memory'] = False
            with mock.patch.object(budget, 'person_line', side_effect=AssertionError('profile opened')):
                self.assertNotIn(PROFILE, system_of(body))
            self.assertNotIn('earendel_personal_memory', body)
        self.assertIn(PROFILE, system_of(self.body()))

    def test_a_disabled_chat_keeps_tool_followups_private_and_leaves_other_chats_enabled(self):
        chat = "one-chat"
        marker = self.file.parent / 'chat-opt-outs' / hashlib.sha256(chat.encode()).hexdigest()[:24] / self.file.name
        marker.parent.mkdir(parents=True)
        marker.touch()
        self.assertFalse(budget.chat_memory_enabled(USER, chat))
        self.assertTrue(budget.chat_memory_enabled(USER, 'other-chat'))
        self.assertTrue(budget.chat_memory_enabled('another-user', chat))
        marker.unlink()
        self.assertTrue(budget.chat_memory_enabled(USER, chat))

    def test_a_tool_continuation_keeps_an_opted_out_draft_private_before_it_has_a_chat_id(self):
        self.file.write_text(json.dumps({'prompt': PROFILE}))
        metadata = {}
        first = self.body()
        first['earendel_personal_memory'] = False
        for request in (first, self.body()):
            sent = asyncio.run(budget.Filter().inlet(request, __user__={'id': USER}, __metadata__=metadata))
            self.assertNotIn(PROFILE, sent['messages'][0]['content'])
            self.assertNotIn('earendel_personal_memory', sent)

    def test_old_profiles_keep_the_persons_words_under_the_localized_heading(self):
        self.file.write_text(json.dumps({'prompt': PROFILE}))
        with mock.patch.dict(os.environ, {'EARENDEL_LANGUAGE': 'en'}):
            prompt = budget.person_line(USER, 'qwen3.5:9b')
            self.assertTrue(prompt.startswith('What the person asked to remember'), prompt)
            self.assertTrue(prompt.endswith('\n- lavoro con Rust e Swift'), prompt)

    def test_a_profile_saved_before_the_placeholder_rule_gets_the_current_heading(self):
        # Acceptance 2026-11-30 (case 2): an invoice whose request named nobody carried the person's name in
        # «From». The host writes the heading only when the profile is saved, so a file saved earlier still
        # has the old one: the chat reads it with the host's current heading, in either language.
        source = (ROOT / 'host/crates/host/src/personal_memory.rs').read_text()
        head = lambda name: json.loads(re.search(rf'pub const {name}: &str = ("(?:[^"\\]|\\.)*");', source).group(1))
        old_it = ('Cosa la persona ha chiesto di ricordare di sé (Memoria, scritto da lei). Serve a risponderle: non scrivere '
                  'il suo nome né questi dati in titoli, testi, file o firme, se la richiesta non lo chiede:')
        old_en = ('What the person asked to remember about themselves (Memory, written by them). It is for answering them: '
                  'do not write their name or these details in titles, texts, files or signatures, unless the request asks for it:')
        self.file.write_text(json.dumps({'prompt': old_it + '\n- mi chiamo Ada', 'prompt_en': old_en + '\n- my name is Ada'}))
        self.assertEqual(budget.person_line(USER, 'qwen3.5:9b'), head('CHAT_HEAD') + '\n- mi chiamo Ada')
        with mock.patch.dict(os.environ, {'EARENDEL_LANGUAGE': 'en'}):
            self.assertEqual(budget.person_line(USER, 'qwen3.5:9b'), head('CHAT_HEAD_EN') + '\n- my name is Ada')
            self.file.write_text(json.dumps({'prompt': old_it + '\n- mi chiamo Ada'}))
            self.assertEqual(budget.person_line(USER, 'qwen3.5:9b'), head('CHAT_HEAD_EN') + '\n- mi chiamo Ada')

    def test_it_is_added_once_across_the_calls_of_a_turn(self):
        self.file.write_text(json.dumps({'prompt': PROFILE}))
        body = self.body()
        budget.arc_system(body, NOW, 'Europe/Rome', user=USER)
        self.assertFalse(budget.arc_system(body, NOW, 'Europe/Rome', user=USER))
        self.assertEqual(body['messages'][0]['content'].count('lavoro con Rust'), 1)

    def test_no_file_an_empty_profile_or_a_broken_file_change_nothing(self):
        plain = system_of(self.body())
        self.assertNotIn('Memoria', plain)
        for text in (json.dumps({'prompt': ''}), '{not json', json.dumps({'prompt': 5}), json.dumps([1])):
            self.file.write_text(text)
            self.assertEqual(system_of(self.body()), plain, text)

    def test_an_oversized_profile_is_cut(self):
        self.file.write_text(json.dumps({'prompt': 'x' * 10_000}))
        self.assertLessEqual(len(budget.person_line(USER, 'qwen3.5:9b')), budget.PERSON_MAX_CHARS)

    def test_another_user_or_no_user_reads_nothing(self):
        self.file.write_text(json.dumps({'prompt': PROFILE}))
        self.assertNotIn('Rust e Swift', system_of(self.body(), user='someone-else'))
        self.assertNotIn('Rust e Swift', system_of(self.body(), user=None))
        self.assertNotIn('Rust e Swift', system_of(self.body(), user='../../etc'))

    def test_a_model_outside_this_mac_needs_the_cloud_switch(self):
        self.file.write_text(json.dumps({'prompt': PROFILE, 'cloud': False}))
        self.assertNotIn('Rust e Swift', system_of(self.body('gpt-oss:120b-cloud')))
        self.assertIn('Rust e Swift', system_of(self.body('qwen3.5:9b')))
        self.file.write_text(json.dumps({'prompt': PROFILE, 'cloud': True}))
        self.assertIn('Rust e Swift', system_of(self.body('gpt-oss:120b-cloud')))


class Wiring(unittest.TestCase):
    def test_the_host_keeps_explicit_messages_and_serves_the_page(self):
        completion = (ROOT / 'host/crates/host/src/task_loop/completion.rs').read_text()
        self.assertIn('crate::personal_memory::keep_explicit(', completion)
        handle = (ROOT / 'host/crates/host/src/task_loop/handle.rs').read_text()
        self.assertIn('route == crate::personal_memory::ROUTE || route.starts_with("/earendel/memory/") => self.memory().await', handle)
        route = handle[handle.index('async fn memory(self)'):]
        route = route[:route.index('crate::personal_memory::answer(')]
        # Since e17d56558 (chat protocol 2.2) the route asks task_loop::identity who calls: the chat's own
        # session is the local person; any other caller must be the native app (as Capacità) with a login
        # Open WebUI accepts.
        self.assertIn('let Some(person) = who(host, &headers, writer).await?', route)
        identity = (ROOT / 'host/crates/host/src/task_loop/identity.rs').read_text()
        person = identity[identity.index('pub async fn person('):]
        person = person[:person.index('\n}\n')]
        self.assertIn('crate::capabilities::refusal(&native_caller(headers))', person)  # the native app only, as Capacità
        self.assertIn('open_webui_login(host, &auth_from(headers))', person)  # a login Open WebUI accepts
        self.assertIn('path_for_user(&user)', handle)
        self.assertIn('if let Some(user) = login_user(host, headers).await?', completion)
        runtime = (ROOT / 'host/crates/host/src/task_loop/runtime_env.rs').read_text()
        self.assertIn('today: Some(today_and_person(job))', runtime)

    def test_the_cap_matches_the_host(self):
        source = (ROOT / 'host/crates/host/src/personal_memory.rs').read_text()
        limit = int(re.search(r'pub const MAX_CHARS: usize = (\d+);', source).group(1))
        self.assertGreater(budget.PERSON_MAX_CHARS, limit)  # the head and the "- " of each line


if __name__ == '__main__':
    unittest.main()
