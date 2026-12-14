"""Every line the chat's plug-ins add to an answer follows Earendel's language (docs/i18n.md). Live test
2026-11-29: «Ho cercato in rete.» appeared above an answer in the English app. English first, Italian as
the localisation; without the language file the lines stay Italian, as the host's do (earendel_i18n).
No app, no model, no network."""
import os
import re
import sys
import tempfile
import unittest
from pathlib import Path
from unittest import mock

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / 'scripts'))
import context_budget as cb  # noqa: E402
import earendel_tabular as tab  # noqa: E402
import file_contract  # noqa: E402
import frontend_prototype  # noqa: E402
import see_image_filter as vision  # noqa: E402

ITALIAN = ('Ho ', 'Cerco', 'Leggo', 'Sto ', 'Non ', 'Ricordo', "L'ho", 'Questa', 'Questo', 'Per ', 'Esportazione',
           'Prototipo', 'Attenzione', 'Query su')


class Language:
    """The app's language file beside arc-settings.json, as the app writes it."""

    def __init__(self, language):
        self.language = language

    def __enter__(self):
        self.folder = tempfile.TemporaryDirectory()
        settings = Path(self.folder.name) / 'arc-settings.json'
        settings.write_text('{}')
        if self.language:
            (Path(self.folder.name) / 'language').write_text(self.language + '\n')
        env = {k: v for k, v in os.environ.items() if k != 'EARENDEL_LANGUAGE'}
        env[cb.ARC_SETTINGS_ENV] = str(settings)
        self.patch = mock.patch.dict(os.environ, env, clear=True)
        self.patch.start()
        return self

    def __exit__(self, *exc):
        self.patch.stop()
        self.folder.cleanup()


def lines():
    """Every fixed line a plug-in adds to an answer, the status lines and the errors the person reads."""
    return [
        cb.web_line(1, 0, cb.WEB_SEARCH), cb.web_line(3, 0, cb.WEB_SEARCH), cb.web_line(0, 1, cb.WEB_PAGE),
        cb.web_line(0, 2, cb.WEB_PAGE), cb.web_done_line(0), cb.web_done_line(1), cb.web_done_line(2),
        cb.say(cb.READING_LINE), cb.say(cb.PARTIAL_LINE), cb.say(cb.UNPREPARED_LINE), cb.say(cb.PENDING_MEMORY_LINE),
        cb.say(cb.PROPOSED_SENTENCE), cb.say(cb.TOO_LONG), cb.say(cb.DEVELOPER_HOST_REQUIRED),
        cb.say(file_contract.SKILL_INPUT_ERROR), cb.say(file_contract.SKILL_UNAVAILABLE),
        cb.say(frontend_prototype.FRONTEND_INPUT_ERROR), cb.say(frontend_prototype.FRONTEND_UNAVAILABLE),
        tab.unverified_note(['12,5'], queried=False), tab.unverified_note(['12,5']), tab.query_line('vendite.csv', 'SELECT 1'),
        tab.weekday_note('scade lunedì 3 novembre 2026', None),
    ]


class PluginLanguage(unittest.TestCase):
    def test_every_plugin_template_preserves_its_fields_in_both_languages(self):
        fields = re.compile(r'\{\w*\}')
        for language in ('it', 'en'):
            with Language(language):
                for plugin in (cb, tab, vision):
                    for key, translation in plugin.ENGLISH.items():
                        with self.subTest(plugin=plugin.__name__, key=key, language=language):
                            self.assertEqual(plugin.say(key), translation if language == 'en' else key)
                            self.assertTrue(translation.strip())
                            self.assertEqual(sorted(fields.findall(key)), sorted(fields.findall(translation)))

    def test_in_english_no_line_is_italian(self):
        with Language('en'):
            said = lines()
            self.assertEqual(cb.web_done_line(0), 'Searched the web.')
            self.assertIn('Searched the web.', said)
            self.assertIn(cb.say(cb.READING_LINE), cb.answer_note({'reading': True}))
            self.assertIn(cb.say(cb.PROPOSED_SENTENCE), cb.without_saved_claims("Ho salvato la tua preferenza."))
        italian = [line for line in said if line is None or line.startswith(ITALIAN)]
        self.assertEqual(italian, [])

    def test_in_italian_or_without_the_file_the_lines_are_as_they_were(self):
        for language in ('it', None):
            with Language(language):
                self.assertEqual(cb.web_done_line(0), 'Ho cercato in rete.')
                self.assertEqual(cb.say(cb.READING_LINE), cb.READING_LINE)
                self.assertEqual(tab.say(tab.NOT_QUERIED_NOTE), tab.NOT_QUERIED_NOTE)
                self.assertEqual(tab.query_line('t.csv', 'SELECT 1'), 'Query su t.csv: SELECT 1')


if __name__ == '__main__':
    unittest.main()
