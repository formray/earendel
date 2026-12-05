"""Earendel in English (docs/i18n.md): the native app's and the chat page's texts have an English
entry in packaging/en.lproj/Localizable.strings, keyed by their Italian; no Italian-looking text
is left outside L(…); the entries keep their values; L10nCheck.swift runs in both languages.
No app launch, no model, no network."""
import os
import re
import shutil
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
PACKAGING = ROOT / 'packaging'
sys.path.insert(0, str(ROOT / 'scripts'))
import i18n_strings  # noqa: E402

PLACEHOLDER = re.compile(r'%(?:(\d+)\$)?@')


def placeholders(text: str) -> list[int]:
    """The argument consumed by each placeholder, including repeated or reordered ones."""
    next_index = 1
    indices = []
    for match in PLACEHOLDER.finditer(text.replace('%%', '')):
        if match[1]:
            indices.append(int(match[1]))
        else:
            indices.append(next_index)
            next_index += 1
    return sorted(indices)


@unittest.skipUnless(shutil.which('plutil'), 'plutil (macOS) not installed')
class Table(unittest.TestCase):
    def setUp(self):
        self.table = i18n_strings.table()
        self.used = i18n_strings.used_keys()

    def test_every_text_the_code_uses_has_english(self):
        missing = {key: where for key, where in self.used.items() if key not in self.table}
        self.assertEqual(missing, {}, 'add these to packaging/en.lproj/Localizable.strings '
                                      '(python3 scripts/i18n_strings.py pending …)')

    def test_no_entry_is_left_that_the_code_no_longer_uses(self):
        unused = sorted(key for key in self.table if key not in self.used)
        self.assertEqual(unused, [], 'remove these entries: no L("…") or t("…") uses them any more')

    def test_positional_arguments_can_reorder_but_cannot_replace_each_other(self):
        self.assertEqual(placeholders('%@ then %@'), placeholders('%2$@ then %1$@'))
        self.assertNotEqual(placeholders('%@ then %@'), placeholders('%2$@ then %2$@'))

    def test_one_earlier_step_has_its_own_rendering(self):
        self.assertEqual(self.table.get('1 passo prima di questi'), '1 step before these')
        self.assertEqual(self.table['%@ passi prima di questi'], '%@ steps before these')

    def test_shortcut_changes_reach_the_title_bar(self):
        window = (PACKAGING / 'EarendelWindow.swift').read_text()
        refresh = window.split('func showShortcutKeys()', 1)[1].split('\n    }', 1)[0]
        for shortcut in ('newSession', 'closeTab', 'toggleSessions', 'toggleRightColumn', 'toggleTerminal'):
            self.assertIn(f'AppShortcuts.keycaps("{shortcut}")', refresh)

    def test_undo_does_not_insert_italian_verbs_or_fallbacks_in_english(self):
        undo = (PACKAGING / 'UndoJob.swift').read_text()
        for literal in ('? "resta"', '? "è"', '? "un file"'):
            self.assertNotIn(literal, undo)

    def test_a_running_job_is_named_consistently_in_the_stop_and_quit_actions(self):
        for key in ('Ferma il lavoro di Arc in questa sessione', 'Esci e ferma il lavoro',
                    'Se esci da Earendel, il lavoro in corso si ferma.',
                    'Salva ferma prima Arc in questo progetto. Se il lavoro non si ferma, il file resta aperto.'):
            with self.subTest(key=key):
                self.assertRegex(self.table[key], r'\bjob\b')

    def test_chat_card_fields_keep_their_named_placeholders(self):
        names = re.compile(r'\{\{(\w+)\}\}')
        for key, translation in self.table.items():
            self.assertEqual(sorted(names.findall(key)), sorted(names.findall(translation)), key)

    def test_the_page_and_the_native_app_use_the_same_section_names(self):
        page = i18n_strings.table(i18n_strings.LOADER_TABLE)
        for key in ('Attività in background', 'File del progetto'):
            self.assertEqual(page[key], self.table[key])

    def test_every_english_text_takes_the_same_values(self):
        wrong = {key: value for key, value in self.table.items() if placeholders(key) != placeholders(value)}
        self.assertEqual(wrong, {})

    def test_display_strings_keep_each_language_on_its_own_side(self):
        italian = {'dalla', 'della', 'nella', 'delle', 'degli', 'questo', 'questa', 'puoi', 'nessun',
                   'sono', 'premi', 'perché', 'rispondi', 'nello', 'viene', 'richiesta'}
        english = {'the', 'are', 'you', 'your', 'was', 'with', 'this', 'that', 'they'}
        for table in (self.table, i18n_strings.table(i18n_strings.LOADER_TABLE)):
            for source, translated in table.items():
                self.assertTrue(translated.strip(), source)
                self.assertFalse(italian.intersection(re.findall(r'\w+', translated.lower())), translated)
                self.assertLess(len(english.intersection(re.findall(r'\w+', source.lower()))), 3, source)

    def test_the_settings_texts_found_italian_in_english_go_through_L(self):
        # Live on b17 in English (2026-12-04): these showed in Italian; the detector missed them.
        for name, text in (('SettingsSections.swift', 'Compatta stringe righe, barra laterale e schede.'),
                           ('Palette.swift', 'Latte e Mocha: pastelli morbidi.'),
                           ('Palette.swift', 'Dawn e Pine: rosa, viola e pino.'),
                           ('AppearanceSettings.swift', 'Sistema (SF Pro)'),
                           ('AppearanceSettings.swift', 'Arrotondato (SF Pro Rounded)')):
            self.assertIn(f'L("{text}")', (PACKAGING / name).read_text(), text)
            self.assertIn(text, self.table, text)

    def test_no_italian_text_outside_L(self):
        left = [f'{path.name}:{lit.line}: {lit.text}' for path in i18n_strings.app_sources()
                for lit in i18n_strings.unwrapped(path)]
        self.assertEqual(left, [], 'write these as L("…"), or end the line with // i18n: keep and say why')

    def test_no_italian_fallback_inside_a_text(self):
        # L("Non rimosso: \\(value?["error"] as? String ?? "errore \\(code)")"): the outer text is
        # translated, the fallback inside it reached the English window in Italian.
        fallback = re.compile(r'\?\?\s*"((?:[^"\\\n]|\\.)*)"')
        left = [f'{path.name}:{n}: {m.group(1)}' for path in i18n_strings.app_sources()
                for n, line in enumerate(path.read_text().split('\n'), 1) if i18n_strings.KEEP not in line
                for m in fallback.finditer(line)
                if i18n_strings.italianish(re.sub(r'\\\((?:[^()]|\([^()]*\))*\)', 'X', m.group(1)), '')]
        self.assertEqual(left, [], 'write the fallback as L("…") too')

    def test_explicit_english_menu_titles_are_not_italian_source_keys(self):
        settings = (PACKAGING / 'SettingsSections.swift').read_text()
        entries = re.findall(r'SettingsMenuEntry\(title: L\("([^"]+)"\)', settings)
        self.assertTrue(entries)
        self.assertEqual(len(entries), settings.count("SettingsMenuEntry("))
        for title in entries:
            self.assertTrue(self.table[title].strip())
            self.assertNotEqual(title, self.table[title])
        self.assertNotIn('english: L("', settings)

    def test_view_menu_titles_match_the_shortcuts_and_terminal_tooltip(self):
        menus = (PACKAGING / 'EarendelWindow.swift').read_text()
        for title, selector in [('Vista semplice', 'useSimpleView'), ('Vista avanzata', 'useAdvancedView')]:
            self.assertIn(f'withTitle: L("{title}"), action: #selector(ChatWindow.{selector}', menus)
        views = (PACKAGING / 'WorkspaceViews.swift').read_text()
        self.assertIn('shown ? L("Nascondi il terminale") : L("Mostra il terminale")', views)

    def test_a_word_before_a_separator_is_found(self):
        src = 'let b = SettingsControl.button("Scarica · " + size, self, nil)\nlet c = "v" + "1.0 · "\n'
        path = Path(tempfile.mkdtemp()) / 'Sample.swift'
        path.write_text(src)
        self.assertEqual([lit.text for lit in i18n_strings.unwrapped(path)], ['Scarica · '])

    def test_the_chat_page_texts_have_english(self):
        page = i18n_strings.table(i18n_strings.LOADER_TABLE)
        used = set(i18n_strings.loader_keys())
        self.assertEqual(sorted(used - set(page)), [], 'add these to packaging/en.lproj/Loader.strings')
        self.assertEqual(sorted(set(page) - used), [], 'remove these from Loader.strings: loader.js no longer uses them')
        names = re.compile(r'\{\{(\w+)\}\}')
        self.assertEqual({k: v for k, v in page.items() if sorted(names.findall(k)) != sorted(names.findall(v))}, {})

    def test_the_microphone_prompt_is_in_english_too(self):
        info = i18n_strings.table(PACKAGING / 'en.lproj' / 'InfoPlist.strings')
        self.assertIn('microphone', info['NSMicrophoneUsageDescription'])

    def test_a_mac_in_another_language_gets_english_from_macos_too(self):
        # English is the fallback (L10n.resolve), so macOS's own choice for this bundle must agree:
        # English as the development region and as the base microphone text, Italian in it.lproj.
        info = (PACKAGING / 'Info.plist').read_text()
        self.assertRegex(info, r'<key>CFBundleDevelopmentRegion</key>\s*<string>en</string>')
        base = re.search(r'<key>NSMicrophoneUsageDescription</key>\s*<string>(.*?)</string>', info, re.S).group(1)
        self.assertIn('microphone', base)
        italian = i18n_strings.table(PACKAGING / 'it.lproj' / 'InfoPlist.strings')
        self.assertIn('microfono', italian['NSMicrophoneUsageDescription'])


# A line the setup writes with a value that is itself a sentence of the engine: the whole line as the
# window gets it (prepare_models.rs `not_loaded`, after the engine's memory plan).
SETUP_SAMPLES = {
    '%@. Chiudi le app che usano più memoria e premi Riprova.':
        'Arc Light non entra in memoria con quello che il Mac ha aperto adesso (servono 9,4 GB compreso il margine, '
        'macOS ne ha liberi 5,1). Chiudi le app che usano più memoria e premi Riprova.',
}


class SetupWindow(unittest.TestCase):
    """The first-start window shows the setup's Italian lines through `setupText` (SetupModel.swift):
    a line it does not know reaches the English window in Italian."""

    def test_every_setup_line_has_english(self):
        lines, templates = i18n_strings.setup_known()
        missing = [f'{where}: {line}' for where, line in i18n_strings.setup_lines()
                   if not i18n_strings.setup_translated(SETUP_SAMPLES.get(line, line), lines, templates)]
        self.assertEqual(missing, [], 'add these to setupLine or setupPatterns in packaging/SetupModel.swift '
                                      '(and their English to Localizable.strings)')

    def test_the_lines_are_found(self):
        found = {line for _, line in i18n_strings.setup_lines()}
        for line in ('Controllo questo Mac.', "Preparo Earendel su questo Mac. La prima volta può volerci un po'.",
                     'Ricerca web pronta.', 'Arc Heavy scaricato.', '%@ non si è caricato: %@. Premi Riprova.'):
            self.assertIn(line, found)

    @unittest.skipUnless(shutil.which('plutil'), 'plutil (macOS) not installed')
    def test_every_known_line_and_template_has_english(self):
        lines, templates = i18n_strings.setup_known()
        table = i18n_strings.table()
        self.assertEqual(sorted(k for k in lines | set(templates) if k.replace('%', '%%').replace('%%@', '%@') not in table), [])


VERB = re.compile(r'(?:\b[Pp]remi|\b[Ff]ai clic su|\b[Ss]cegli|\b[Tt]occa)\s+((?:«[^»]+»)|(?:[^\s.,:;!?«»]+(?:\s[^\s.,:;!?«»]+){0,3}))')


def named_controls(key: str, table: dict) -> list[str]:
    """The controls an Italian text tells the person to press, by their label: the longest run of
    words after «premi», «fai clic su», «scegli», «tocca» that is itself a text of the table."""
    out = []
    for m in VERB.finditer(key):
        words = m.group(1).strip('«»').split(' ')
        for n in range(len(words), 0, -1):
            label = ' '.join(words[:n])
            if label[:1].isupper() and label in table and label != key:
                out.append(label)
                break
    return out


@unittest.skipUnless(shutil.which('plutil'), 'plutil (macOS) not installed')
class ControlNames(unittest.TestCase):
    """«Premi Riprova» next to a button labelled «Try again» in English must not say «press Retry»:
    a text names a control by the English of that control's own label."""

    def test_a_control_is_named_by_its_label(self):
        table = i18n_strings.table()
        wrong = {key: english for key, english in table.items()
                 for label in named_controls(key, table) if table[label].lower() not in english.lower()}
        self.assertEqual(wrong, {}, 'name the control by its English label (Localizable.strings)')

    def test_the_controls_are_found(self):
        table = {'Riprova': 'Try again', 'Salva indirizzo': 'Save address', 'Collega': 'Connect'}
        self.assertEqual(named_controls('Libera spazio e premi Riprova: i dati restano.', table), ['Riprova'])
        self.assertEqual(named_controls('Scrivi prima l’indirizzo e premi Salva indirizzo.', table), ['Salva indirizzo'])
        self.assertEqual(named_controls('Premi Collega: Earendel chiede.', table), ['Collega'])
        self.assertEqual(named_controls('premi di nuovo per scrivere', table), [])


class Keys(unittest.TestCase):
    def test_keys_are_built_as_swift_builds_them(self):
        src = 'L("Elimina «\\(name)» al \\(Int(x * 100)) %")\nL("Annulla", context: "undo")\nfoo("Chiudi")\n'
        path = Path(tempfile.mkdtemp()) / 'Sample.swift'
        path.write_text(src)
        self.assertEqual(i18n_strings.swift_keys(path), ['Elimina «%@» al %@ %%', 'Annulla #undo'])
        self.assertEqual([lit.text for lit in i18n_strings.unwrapped(path)], ['Chiudi'])

    def test_the_build_ships_both_languages(self):
        build = (ROOT / 'scripts' / 'build-mac-app.sh').read_text()
        self.assertIn('packaging/L10n.swift', build)
        self.assertIn('cp packaging/en.lproj/*.strings', build)
        info = (PACKAGING / 'Info.plist').read_text()
        self.assertRegex(info, r'<key>CFBundleLocalizations</key>\s*<array>\s*<string>it</string>\s*<string>en</string>')
        self.assertNotIn('packaging/L10nCheck.swift', build)  # its own @main

    def test_the_language_reaches_the_chat_and_the_host(self):
        window = (PACKAGING / 'EarendelWindow.swift').read_text()
        self.assertIn('L10n.bootstrap()', window)
        self.assertIn("localStorage.setItem('locale', '\\(preferredLocale())');", window)
        self.assertIn('settings.onRestart = { relaunch() }', window)
        self.assertIn('window.__earendelEN = \\(L10n.loaderTableJSON())', window)


@unittest.skipUnless(shutil.which('swiftc'), 'swiftc not installed')
class Check(unittest.TestCase):
    def test_both_languages(self):
        sources = [str(PACKAGING / name) for name in ('WindowChrome.swift', 'HelpWindow.swift', 'L10n.swift', 'L10nCheck.swift')]
        with tempfile.TemporaryDirectory() as directory:
            binary = Path(directory) / 'l10n-check'
            built = subprocess.run(['swiftc', '-parse-as-library', '-target', 'arm64-apple-macosx13.0', '-o', str(binary), *sources,
                                    '-framework', 'Cocoa'], capture_output=True, text=True, timeout=600)
            self.assertEqual(built.returncode, 0, built.stderr[-4000:])
            for language in ('it', 'en'):
                support = Path(directory) / f'support-{language}'
                env = dict(os.environ, EARENDEL_LANGUAGE=language, EARENDEL_L10N_DIR=str(PACKAGING / 'en.lproj'),
                           EARENDEL_SUPPORT_DIR=str(support), EARENDEL_TEST_ISOLATION='1')
                ran = subprocess.run([str(binary)], capture_output=True, text=True, timeout=60, env=env)
                self.assertEqual(ran.returncode, 0, f'{language}: {ran.stderr}')
                self.assertIn(f'ok ({language})', ran.stdout)


if __name__ == '__main__':
    unittest.main()
