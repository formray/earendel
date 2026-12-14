"""Earendel launches in English (docs/i18n.md): every Italian sentence a shipped chat plug-in can show the
person or tell the model has an English counterpart. Live test 2026-11-29: the English app still spoke Italian
from the plug-ins' notes, tool descriptions, errors and instructions. This scan is the plug-ins' twin of the host's
`done_files_have_no_untranslated_italian` (host/crates/i18n/src/tests.rs). No app, no model, no network."""
import ast
import re
import sys
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / 'scripts'))

# The Python the app ships to the chat (scripts/build-mac-app.sh, pin-chat-models' bundles).
SHIPPED = ['context_budget.py', 'write_file_tool.py', 'see_image_filter.py', 'calculator.py', 'frontend_prototype.py',
           'developer_intent.py', 'rea_intent.py', 'file_contract.py', 'reasoning.py', 'earendel_tabular.py',
           'earendel_media.py', 'earendel_project_reply.py']

WORDS = {'il', 'lo', 'la', 'le', 'gli', 'non', 'di', 'per', 'che', 'una', 'uno', 'del', 'della', 'nel', 'con', 'sono',
         'ho', 'questo', 'questa', 'puoi', 'ancora', 'niente', 'nessun', 'nessuna', 'errore', 'richiesta', 'risposta'}
ENGLISH = {'the', 'is', 'are', 'was', 'were', 'and', 'with', 'when', 'what', 'this', 'that', 'you', 'your', 'not'}

# (file, literal prefix, why it stays Italian).
KEEP = [
    ('calculator.py', 'moltiplicato per', 'words matched in the person\'s question'),
    ('calculator.py', 'diviso per', 'words matched in the person\'s question'),
    ('calculator.py', 'Quanto fa 18 più 30?', 'the self-check\'s own sample input'),
    ('calculator.py', 'Il valore è 24.', 'the self-check\'s own sample answer'),
    ('context_budget.py', 'gli è sono era che', 'words that recognise an Italian message'),
    ('context_budget.py', 'Preferisco il tè', 'the self-check\'s own sample input'),
    ('context_budget.py', ' Ora scelgo il caffè.', 'the self-check\'s own sample input'),
    ('context_budget.py', 'Ora scelgo il caffè.', 'the self-check\'s own sample input'),
    ('context_budget.py', 'Qual è ', 'the self-check\'s own sample input'),
    ('context_budget.py', 'Riassumi il contratto', 'the self-check\'s own sample input'),
    ('context_budget.py', 'Sei Arc', 'the Italian identity line; ON_THE_MAC_EN and the English line beside it'),
    ('context_budget.py', 'Oggi è ', 'the Italian date line; today_line writes the English one in English'),
    ('context_budget.py', '. Per l\'ora esatta', 'the Italian date line; today_line writes the English one in English'),
    ('context_budget.py', 'Personalità scelta dalla persona', 'PERSONALITIES; PERSONALITIES_EN beside it'),
    ('context_budget.py', '\n\n[Earendel: rispondi in italiano.]', 'the reminder for an Italian message'),
    ('developer_intent.py', '\n\nRichiesta successiva dell’utente:\n', 'internal: joins requests to decide the route, never sent to the model'),
    ('developer_intent.py', '\n\nRisposte dell’utente alle domande:\n', 'internal: joins requests to decide the route, never sent to the model'),
    ('developer_intent.py', 'una cartella della persona', 'internal: the filter\'s own copy of the request, never sent to the model'),
    ('developer_intent.py', 'Lavora sul progetto locale', 'the Italian instruction; developer_instruction writes the English one in English'),
    ('reasoning.py', 'Rispondi', 'the self-check\'s own sample input'),
    ('reasoning.py', 'Copia soltanto', 'the self-check\'s own sample input'),
    ('reasoning.py', 'Quale bevanda', 'the self-check\'s own sample input'),
    ('reasoning.py', 'Qual è', 'the self-check\'s own sample input'),
    ('reasoning.py', "Nel testo c'è", 'the self-check\'s own sample input'),
    ('reasoning.py', 'Spiega perché', 'the self-check\'s own sample input'),
    ('reasoning.py', 'Confronta questi', 'the self-check\'s own sample input'),
    ('reasoning.py', 'Riassumi', 'the self-check\'s own sample input'),
    ('reasoning.py', 'Quanto fa', 'the self-check\'s own sample input'),
    ('reasoning.py', '2 più 3 più 4', 'the self-check\'s own sample input'),
    ('reasoning.py', 'Calcola il totale.', 'the self-check\'s own sample input'),
    ('reasoning.py', 'Crea una nota breve', 'the self-check\'s own sample input'),
    ('reasoning.py', 'Esporta un PDF', 'the self-check\'s own sample input'),
    ('reasoning.py', 'Salva questo elenco', 'the self-check\'s own sample input'),
    ('reasoning.py', 'Cerca sul web', 'the self-check\'s own sample input'),
    ('reasoning.py', 'tentativo ', 'status_line: not run in the chat (the host\'s handle.rs writes the status, in both languages)'),
    ('reasoning.py', 'Questa richiesta è scaduta', 'not run in the chat: only apply_request and choose are (context_budget); the host\'s Rust port writes the status and the expiry, in both languages (reasoning.rs, handle.rs)'),
    ('reasoning.py', 'Risposta incompleta:', 'not run in the chat: only apply_request and choose are (context_budget); the host\'s Rust port writes the status and the expiry, in both languages (reasoning.rs, handle.rs)'),
    ('reasoning.py', 'Invio la richiesta.', 'not run in the chat: only apply_request and choose are (context_budget); the host\'s Rust port writes the status and the expiry, in both languages (reasoning.rs, handle.rs)'),
    ('reasoning.py', 'In attesa della risposta.', 'not run in the chat: only apply_request and choose are (context_budget); the host\'s Rust port writes the status and the expiry, in both languages (reasoning.rs, handle.rs)'),
    ('reasoning.py', 'Verifico il calcolo.', 'not run in the chat: only apply_request and choose are (context_budget); the host\'s Rust port writes the status and the expiry, in both languages (reasoning.rs, handle.rs)'),
    ('reasoning.py', 'Arc legge la richiesta', 'not run in the chat: only apply_request and choose are (context_budget); the host\'s Rust port writes the status and the expiry, in both languages (reasoning.rs, handle.rs)'),
    ('reasoning.py', 'File: ', 'not run in the chat: only apply_request and choose are (context_budget); the host\'s Rust port writes the status and the expiry, in both languages (reasoning.rs, handle.rs)'),
    ('reasoning.py', 'modalità Progetto', 'not run in the chat: only apply_request and choose are (context_budget); the host\'s Rust port writes the status and the expiry, in both languages (reasoning.rs, handle.rs)'),
    ('reasoning.py', 'il modello non ha scelto in tempo', 'not run in the chat: only apply_request and choose are (context_budget); the host\'s Rust port writes the status and the expiry, in both languages (reasoning.rs, handle.rs)'),
    ('reasoning.py', 'risposta alle domande del progetto', 'not run in the chat: only apply_request and choose are (context_budget); the host\'s Rust port writes the status and the expiry, in both languages (reasoning.rs, handle.rs)'),
    ('reasoning.py', 'Progetto: ', 'not run in the chat: only apply_request and choose are (context_budget); the host\'s Rust port writes the status and the expiry, in both languages (reasoning.rs, handle.rs)'),
    ('reasoning.py', 'Scrivi soltanto quel valore', 'the Italian line; apply_request writes the English one in English'),
    ('see_image_filter.py', '\ntitle: Vede le foto', 'Open WebUI\'s front matter; pin-chat-models names the filter in Earendel\'s language'),
    ('see_image_filter.py', "che testo c'è?", 'the self-check\'s own sample input'),
    ('see_image_filter.py', 'che colore è?', 'the self-check\'s own sample input'),
    ('see_image_filter.py', 'cerca sul web chi', 'the self-check\'s own sample input'),
    ('write_file_tool.py', 'ciao àèé', 'the self-check\'s own sample content'),
    ('write_file_tool.py', 'Titolo\n\nUna riga', 'the self-check\'s own sample content'),
    ('write_file_tool.py', 'nome di file', 'the self-check\'s own expected text'),
    ('write_file_tool.py', 'nessuno attende', 'the self-check\'s own message'),
    ('write_file_tool.py', 'la cancellazione', 'the self-check\'s own message'),
    ('write_file_tool.py', 'non è riuscito', 'the self-check\'s own message'),
    ('frontend_prototype.py', '"use strict";', 'the prototype\'s script; _fp_JS_EN beside it'),
]


def italian(text):
    if ' ' not in text or len(text) < 4:
        return False
    bare = re.sub(r'\{[^\s{}]*\}', '', text)
    words = [w for w in re.split(r"[^\w\-]", bare) if w]
    if not any(len(re.sub(r'[^A-Za-zÀ-ÿ]', '', w)) >= 3 for w in words):
        return False
    if re.search(r'[àèéìòùÈ]', text):
        return True
    if any(w.lower() in ENGLISH for w in words):
        return False  # an English sentence («per», «con», «di» are English or code too)
    if any(c in text for c in '«»'):
        return True
    return any(w.lower() in WORDS for w in words)


def regex(text):
    """A pattern matched in the person's words, not a text anyone reads."""
    return bool(re.search(r'\(\?[:=!<iP]|\\[bswd]|\[\^|\(\?i\)', text))


def rust_text(body):
    """The value of a Rust string literal's body."""
    out, i = [], 0
    while i < len(body):
        c = body[i]
        if c != '\\':
            out.append(c)
            i += 1
            continue
        nxt = body[i + 1]
        if nxt == 'u':
            close = body.index('}', i)
            out.append(chr(int(body[i + 3:close], 16)))
            i = close + 1
            continue
        out.append({'n': '\n', 't': '\t', '"': '"', '\\': '\\', "'": "'", '0': '\0'}.get(nxt, nxt))
        i += 2
    return ''.join(out)


def host_keys():
    """The Italian keys of the host's English table (host/crates/i18n/src/en.rs): the Rust port of a
    function shows that text in English."""
    src = (ROOT / 'host' / 'crates' / 'i18n' / 'src' / 'en.rs').read_text()
    return {rust_text(m.group(1)) for m in re.finditer(r'^\s*\("((?:[^"\\]|\\.)*)",', src, re.M)}


def counterparts():
    """Every Italian text with its English beside it in a plug-in (the ENGLISH-style tables)."""
    import importlib
    found = set()
    for name in ('context_budget', 'earendel_tabular', 'see_image_filter', 'write_file_tool', 'developer_intent',
                 'frontend_prototype'):
        module = importlib.import_module(name)
        for table in ('ENGLISH', 'DEVELOPER_ENGLISH'):
            found |= set(getattr(module, table, {}) or {})
        for italian_ui in ('_fp_UI',):
            found |= {v for v in getattr(module, italian_ui, {}).values() if isinstance(v, str)}
    return found


LANGUAGE_CHECKS = ('app_language(', 'earendel_english(', 'see_english(', '_fp_english(', 'app_english(', 'if english')


def paired(tree, source):
    """Literals written beside their English: inside a function that branches on Earendel's language,
    or the value of a module-level NAME whose NAME_EN is assigned in the same module."""
    ids = set()
    names = {t.id for n in tree.body if isinstance(n, ast.Assign) for t in n.targets if isinstance(t, ast.Name)}
    for n in tree.body:
        if isinstance(n, ast.Assign) and any(isinstance(t, ast.Name) and t.id + '_EN' in names for t in n.targets):
            ids |= {id(c) for c in ast.walk(n)}
    for n in ast.walk(tree):
        if isinstance(n, (ast.FunctionDef, ast.AsyncFunctionDef)):
            body = ast.get_source_segment(source, n) or ''
            if any(check in body for check in LANGUAGE_CHECKS):
                ids |= {id(c) for c in ast.walk(n)}
    return ids


def docstrings(tree):
    out = set()
    for n in ast.walk(tree):
        if isinstance(n, (ast.FunctionDef, ast.AsyncFunctionDef, ast.ClassDef, ast.Module)) and n.body \
                and isinstance(n.body[0], ast.Expr) and isinstance(n.body[0].value, ast.Constant):
            out.add(id(n.body[0].value))
    return out


class EnglishSources(unittest.TestCase):
    def test_no_shipped_plugin_has_an_italian_sentence_without_english(self):
        known = counterparts() | host_keys()
        left = []
        for name in SHIPPED:
            source = (ROOT / 'scripts' / name).read_text()
            tree = ast.parse(source)
            skip = docstrings(tree) | paired(tree, source)
            for node in ast.walk(tree):
                if not (isinstance(node, ast.Constant) and isinstance(node.value, str)) or id(node) in skip:
                    continue
                text = node.value
                if not italian(text) or regex(text) or text in known:
                    continue
                if any(f == name and text.startswith(p) for f, p, _ in KEEP):
                    continue
                left.append(f'{name}:{node.lineno}: {text[:90]!r}')
        self.assertEqual(left, [], 'give these an English counterpart, or add them to KEEP with the reason')

    def test_plugin_tables_resolve_from_the_language_file_in_both_directions(self):
        import os
        import tempfile
        from unittest.mock import patch
        import context_budget
        import earendel_tabular
        import see_image_filter
        import write_file_tool
        with tempfile.TemporaryDirectory() as folder, patch.dict(os.environ, {
                'EARENDEL_LANGUAGE': '', 'EARENDEL_ARC_SETTINGS': str(Path(folder) / 'arc-settings.json')}):
            for language in ('en', 'it'):
                (Path(folder) / 'language').write_text(language)
                for module in (context_budget, earendel_tabular, see_image_filter, write_file_tool):
                    for source, translation in module.ENGLISH.items():
                        with self.subTest(module=module.__name__, source=source, language=language):
                            english_words = set(re.findall(r'\w+', source.lower())) & ENGLISH
                            self.assertLess(len(english_words), 3, source)
                            self.assertNotRegex(translation.lower(), r'\b(dalla|della|nella|rispondi|questa|questo|puoi|nessun|richiesta)\b')
                            self.assertEqual(module.say(source), translation if language == 'en' else source)
                            self.assertEqual(sorted(re.findall(r'\{\w*\}', source)),
                                             sorted(re.findall(r'\{\w*\}', translation)))
                note = context_budget.answer_note({'reading': True})
                failed = context_budget.say(context_budget.UNPREPARED_NOTE)
                warning = earendel_tabular.weekday_note('Scade lunedì 3 novembre 2026')
                english_warning = earendel_tabular.weekday_note('Due Monday, November 3, 2026')
                self.assertEqual(warning, english_warning)
                self.assertEqual(warning, earendel_tabular.weekday_note('Due Monday 3 November 2026'))
                self.assertIsNone(earendel_tabular.weekday_note('Due Monday, November 2026'))
                self.assertIsNone(earendel_tabular.weekday_note('Due FRİDAY 3 November 2026'))
                table = write_file_tool.search_table('Name;Amount\nAda;12\nLin;17', 'Ada', '', True)
                if language == 'it':
                    self.assertIn('3 novembre 2026 è martedì, non lunedì', warning)
                    self.assertIn('una sola riga', table['note'])
                    self.assertIn('Hai davanti solo una parte', note)
                    self.assertIn('Inizia la risposta', failed)
                else:
                    self.assertIn('November 3, 2026 is a Tuesday, not Monday', warning)
                    self.assertIn('one matching row', table['note'])
                    self.assertIn('Only part', note)
                    self.assertIn('Begin the answer', failed)

    def test_prompt_pairs_keep_the_tools_limits_and_protocol_fields_in_order(self):
        import json
        import file_contract as files
        import frontend_prototype as frontend
        from test_chat_language import rust_prompt

        def check(left, right, tokens, name):
            self.assertEqual(re.findall(tokens, left), re.findall(tokens, right), name)

        pairs = [(rust_prompt('ARC_SYSTEM'), rust_prompt('ARC_SYSTEM_EN'), 'Arc'),
                 (files.FILE_INSTRUCTION, files.FILE_INSTRUCTION_EN, 'file'),
                 (files.SKILL_FILE_INSTRUCTION, files.SKILL_FILE_INSTRUCTION_EN, 'exact file'),
                 (frontend.FRONTEND_INSTRUCTION, frontend.FRONTEND_INSTRUCTION_EN, 'prototype')]
        for left, right, name in pairs:
            check(left, right, r'\b(?:write_file|search_web|fetch_url|search_document|\d+)\b|\{\w+\}', name)

        def compare(left, right, path):
            if isinstance(left, dict):
                self.assertEqual(left.keys(), right.keys(), path)
                for key in left:
                    compare(left[key], right[key], path + '/' + key)
            elif isinstance(left, list):
                self.assertEqual(len(left), len(right), path)
                for i, (a, b) in enumerate(zip(left, right)):
                    compare(a, b, path + '/' + str(i))
            elif isinstance(left, str):
                check(left, right, r'\b\d+\b|\b\w+_\w+\b|\{\w*\}', path)

        folder = ROOT / 'host/crates/job/src/rea_job'
        compare(json.loads((folder / 'texts.json').read_text()),
                json.loads((folder / 'texts_en.json').read_text()), 'REA')

    def test_catalog_announces_one_result_in_each_language(self):
        import subprocess
        import frontend_prototype as fp
        # Execute the actual exported script with one visible card and an empty filter.
        browser = """
const statusNode = {};
const field = {value: "", addEventListener() {}};
const card = {textContent: "Test", dataset: {}};
global.document = {
    getElementById: id => ({status: statusNode, search: field, filter: field})[id],
    querySelectorAll: selector => selector === ".card" ? [card] : []
};
"""
        for ui, expected in ((fp._fp_UI, "1 risultato"), (fp._fp_UI_EN, "1 result")):
            program = browser + ui['js'] + "\nconsole.log(statusNode.textContent);"
            result = subprocess.run(['node', '-e', program], capture_output=True, text=True, check=True)
            self.assertEqual(result.stdout.strip(), expected)

    def test_the_tools_the_model_reads_have_english_descriptions(self):
        import write_file_tool
        tree = ast.parse((ROOT / 'scripts' / 'write_file_tool.py').read_text())
        tools = next(n for n in tree.body if isinstance(n, ast.ClassDef) and n.name == 'Tools')
        methods = [f.name for f in tools.body if isinstance(f, (ast.FunctionDef, ast.AsyncFunctionDef)) and ast.get_docstring(f)]
        self.assertEqual(sorted(methods), sorted(write_file_tool.TOOL_DOCS_EN))
        for name in methods:
            it = ast.get_docstring(next(f for f in tools.body if getattr(f, 'name', '') == name))
            en = write_file_tool.TOOL_DOCS_EN[name]
            self.assertEqual([p.split(':')[1] for p in re.findall(r':param \w+:', it)],
                             [p.split(':')[1] for p in re.findall(r':param \w+:', en)], name)
            self.assertFalse(italian(en.split(':param')[0]), name)
            self.assertNotRegex(en, r'\b(oggi|Importo|Cliente|Scadenza)\b', name)


class EnglishBehaviour(unittest.TestCase):
    """What the plug-ins say and tell the model, with the app in English, run for real."""

    def setUp(self):
        import os
        from unittest import mock
        self.patch = mock.patch.dict(os.environ, {'EARENDEL_LANGUAGE': 'en'})
        self.patch.start()

    def tearDown(self):
        self.patch.stop()
        import importlib
        import write_file_tool
        importlib.reload(write_file_tool)  # the Italian tool descriptions again for the other tests

    def test_the_chat_model_is_told_english_for_calculations_projects_and_files(self):
        import developer_intent
        import file_contract
        import reasoning
        body = {'messages': [{'role': 'user', 'content': 'Quanto fa 18 più 30? Rispondi soltanto con il numero.'}]}
        reasoning.apply_request(body)
        system = body['messages'][0]['content']
        self.assertTrue(system.startswith(reasoning.MARKER_EN) and 'Write only that value' in system, system)
        self.assertTrue(developer_intent.developer_instruction({'runtime': 'rust'}, True).startswith('Work on the requested local project'))
        invalid = {'skill_error': 'input_invalid'}
        self.assertIn('Se vuoi usare un linguaggio specifico', developer_intent.developer_instruction(invalid, False))
        help_text = developer_intent.developer_instruction(invalid, True)
        self.assertIn('Describe the project', help_text)
        self.assertIn('If you want a specific language, name it.', help_text)
        self.assertTrue(file_contract.file_instruction({'suffix': '.pdf'}).startswith('This request needs a real attachment'))
        for text in (system, developer_intent.developer_instruction({'runtime': 'rust'}, True), file_contract.file_instruction({'suffix': '.pdf'})):
            self.assertFalse(italian(text), text)

    def test_the_prototype_is_english_and_verifies_in_either_language(self):
        import json
        import frontend_prototype as fp
        body = {'messages': [{'role': 'user', 'content':
                'Create a frontend prototype named demo.html with this brief:\n```text\nA catalog of two workshops.\n```'}]}
        contract = fp.frontend_prototype(body)
        design = {'version': 1, 'title': 'Workshop', 'description': 'Try local activities.', 'layout': 'catalog', 'accent': 'teal',
                  'items': [{'title': 'Pottery', 'description': 'A practical lab.', 'tag': 'Art'}]}
        english = fp.render_prototype(json.dumps(design), contract)
        italian_page = fp.render_prototype(json.dumps(design), contract, fp._fp_UI)
        self.assertIn(b'<html lang="en">', english)
        self.assertNotIn('Prototipo'.encode(), english)
        self.assertTrue(fp.verify_prototype(english, contract) and fp.verify_prototype(italian_page, contract))

    def test_errors_notes_and_tool_descriptions_are_english(self):
        import importlib
        import earendel_tabular
        import see_image_filter
        import write_file_tool
        importlib.reload(write_file_tool)
        self.assertTrue(write_file_tool.Tools.search_document.__doc__.startswith('Search an exact text'))
        with self.assertRaises(ValueError) as said:
            write_file_tool.prepare('', 'x')
        self.assertEqual(str(said.exception), 'I created nothing: a file name is needed, for example note.txt.')
        self.assertTrue(see_image_filter.say(see_image_filter.FAILURES['tempo']).startswith('The photo could not be read'))
        self.assertEqual(see_image_filter.say(see_image_filter.MARKER), see_image_filter.MARKER_EN)
        self.assertTrue(earendel_tabular.say(earendel_tabular.BAD_OPERATOR).startswith('Invalid condition'))


if __name__ == '__main__':
    unittest.main()
