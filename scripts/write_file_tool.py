"""
title: Scrivi un file
author: Earendel
description: Crea un file nella chat, pronto da scaricare.
version: 0.1.0
"""

import asyncio
import csv
import hashlib
import io
import json
import mimetypes
import os
import re
import threading
import uuid
import zipfile
from xml.sax.saxutils import escape as xml_escape

from file_contract import requested_file, SKILL_ID, SKILL_VERSION, earendel_english
from frontend_prototype import FRONTEND_ID, render_prototype

try:  # next to Open WebUI in the chat bundle (scripts/earendel_tabular.py)
    import earendel_tabular
except ImportError:  # an older bundle: tables are searched as stored
    earendel_tabular = None

MAX_CHARS = 1_500_000
WRITTEN = {}
IN_FLIGHT = {}
WRITE_GUARD = threading.Lock()


SEARCH_LINES = 60
WHERE_LINES = 5
# A cut result also lists every line found (number and start) while the list stays this short.
ALL_LINES_CHARS = 6000
# Open WebUI's own reader of the chat's files (it checks the person may read each one); tests replace it.
ACCESSIBLE_FILES = None
# The text of an uploaded file as the person wrote it (file -> str or None); tests replace it.
ORIGINAL_TEXT = None
TABLE_SUFFIXES = ('.csv', '.tsv')
# The local path of an uploaded file (file -> str or None) and the host's table engine
# (path, name, sql, limit -> dict or None); tests replace them.
STORED_PATH = None
HOST_TABLE = None


FILE_ID_KEY = 'earendel_file_id'


def chat_files(files):
    """The chat's files as Open WebUI's reader wants them: the chat filter gave a table's item its
    card or sample as text and kept the file's id (context_budget.FILE_ID_KEY); that item is a file
    again here, so the reader still checks the person may read it."""
    out = []
    for item in files or []:
        if isinstance(item, dict) and item.get('type') == 'text' and item.get(FILE_ID_KEY):
            out.append({'type': 'file', 'id': item[FILE_ID_KEY], 'name': item.get('name')})
        else:
            out.append(item)
    return out


def stored_path(file):
    """Where Open WebUI keeps the uploaded file on this Mac; None when unknown."""
    if STORED_PATH is not None:
        return STORED_PATH(file)
    try:
        from open_webui.storage.provider import Storage
        return Storage.get_file(file.path)
    except Exception:
        return None


def original_text(file):
    """The uploaded file's own text, read through Open WebUI's storage; None when unreadable."""
    if ORIGINAL_TEXT is not None:
        return ORIGINAL_TEXT(file)
    try:
        from open_webui.storage.provider import Storage
        with open(Storage.get_file(file.path), 'rb') as handle:
            raw = handle.read(MAX_CHARS * 4)
    except Exception:
        return None
    for encoding in ('utf-8-sig', 'cp1252'):
        try:
            return raw.decode(encoding)
        except UnicodeDecodeError:
            continue
    return None


def search_table(original, text, also, ignore_case, offset=0, last=None, where=None, today=None):
    """A table searched on its own rows: each line found keeps its text and gets its cells.

    The name of a column takes every row (filtered by `also` and `where`), and the numeric columns of
    all the rows found, not only those shown, are summed exactly in "totals". `where` keeps rows by a
    number, a date or a value (earendel_tabular.conditions); live final28f: «quanto è oltre 90 giorni»
    over 874 rows is a condition, not a word to find."""
    sep = earendel_tabular.delimiter(original)
    if sep is None:
        return None
    body = original.lstrip('\ufeff').replace('\r\n', '\n')
    columns = earendel_tabular.parse(body.split('\n', 1)[0], sep)['columns']
    fold = (lambda value: value.casefold()) if ignore_case else (lambda value: value)
    every_row = any(fold(name) == fold(text.strip()) for name in columns)
    keep = None
    if where and where.strip():
        rule = earendel_tabular.conditions(where, columns, earendel_tabular.parse(original, sep)['rows'], today)
        if isinstance(rule, str):
            return {'columns': columns, 'text': text, 'where': where, 'occurrences': 0, 'lines_found': 0, 'lines': [],
                    'truncated': False, 'first': None, 'last': None, 'error': rule, 'note': rule}
        keep = lambda number, line: number > 1 and rule(earendel_tabular.parse_line(line, sep, columns))
    # A column's total over conditions: the totals are the answer, a few rows show what was kept (with
    # 60 rows and their cells one call was about 46,000 characters to read).
    limit = WHERE_LINES if keep is not None and every_row else SEARCH_LINES
    found = search_text(body, text, also, ignore_case, limit=limit, offset=offset, last=last, every_row=every_row, keep=keep)
    if keep is not None:
        found['where'] = where
        found.pop('all_lines', None)
    for line in [*found['lines'], found['first'], found['last']]:
        if line and line['line'] > 1 and 'cells' not in line:
            line['cells'] = earendel_tabular.parse_line(line['text'], sep, columns)
    _, matches = _matches(body, text, also, ignore_case, every_row, keep)
    rows = [earendel_tabular.parse_line(line, sep, columns) for number, line in matches if number > 1]
    sums = earendel_tabular.totals(columns, rows)
    notes = [found['note']] if found.get('note') else []
    if sums:
        found['totals'] = sums
        notes.append(say(SINGLE_TOTAL_NOTE) if len(rows) == 1 else say(TOTALS_NOTE).format(len(rows)))
    elif not matches:
        notes.append(say(NO_ROWS_NOTE).format(", ".join(columns)))
    if notes:
        found['note'] = ' '.join(notes)
    return {'columns': columns, **found}


def _count(value, default, highest):
    try:
        value = int(value)
    except (TypeError, ValueError):
        return default
    return min(max(value, 0), highest)


def _matches(content, text, also=None, ignore_case=True, every_row=False, keep=None):
    """(occurrences, [(line number, line)]) of `text`; with `every_row`, every non-empty line after
    the first (a table's rows, asked by column name), each counted once."""
    fold = (lambda value: value.casefold()) if ignore_case else (lambda value: value)
    needle, extra = fold(text), fold(also) if also else None
    occurrences, matches = 0, []
    for number, line in enumerate(content.split('\n'), 1):
        folded = fold(line)
        if every_row:
            if number == 1 or not line.strip() or (extra and extra not in folded):
                continue
            occurrences += 1
        elif needle not in folded or (extra and extra not in folded):
            continue
        else:
            occurrences += folded.count(needle)
        if keep is not None and not keep(number, line):
            occurrences -= 1 if every_row else folded.count(needle)
            continue
        matches.append((number, line))
    return occurrences, matches


def search_text(content, text, also=None, ignore_case=True, limit=SEARCH_LINES, offset=0, last=None, every_row=False, keep=None):
    """Exact occurrences of `text` in `content`, line by line; with `also`, only lines containing it too.

    At most `limit` lines are shown, from `offset` on (or the `last` ones). The first and the last line
    found are always given, and a cut result says how to get the rest: on 2026-10-30 a model read the
    60th of 61 lines as the last one and answered "Sezione 59" for the highest section."""
    occurrences, matches = _matches(content, text, also, ignore_case, every_row, keep)
    found = len(matches)
    last = _count(last, 0, limit)
    start = max(found - last, 0) if last else _count(offset, 0, found)
    window = matches[start:start + (last or limit)]
    entry = lambda match: {'line': match[0], 'text': match[1][:400]}
    result = {'text': text, 'also': also, 'occurrences': occurrences, 'lines_found': found,
              'lines': [entry(m) for m in window], 'truncated': len(window) < found,
              'first': entry(matches[0]) if matches else None,
              'last': entry(matches[-1]) if matches else None,
              'shown': {'from': start + 1 if window else 0, 'to': start + len(window), 'of': found}}
    if result['truncated']:
        after = start + len(window)
        more = (say(MORE_NEXT).format(after, min(limit, found)) if after < found else say(MORE_FIRST))
        result['note'] = say(PARTIAL_NOTE).format(result["shown"]["from"], result["shown"]["to"], found, more)
        compact = [f'{number}: {line[:60]}' for number, line in matches]
        if sum(len(item) for item in compact) <= ALL_LINES_CHARS:
            result['all_lines'] = compact
    return result


SINGLE_TOTAL_NOTE = 'Le somme in "totals" sono esatte e calcolate su una sola riga trovata: usale così come sono.'
TOTALS_NOTE = 'Le somme in "totals" sono somme esatte calcolate su tutte le {} righe trovate, anche quelle non mostrate: usale così come sono.'
NO_ROWS_NOTE = ('Nessuna riga trovata: nessun totale calcolato, non dare numeri come calcolati dal file. '
                'Colonne: {}; per sommare una colonna cerca il suo nome, con also per filtrare (per esempio un anno).')
MORE_NEXT = 'offset={} (le successive) oppure last={} (le ultime)'
MORE_FIRST = 'offset=0 (dalla prima)'
PARTIAL_NOTE = ('Risultato parziale: mostrate le righe trovate da {} a {} su {}. La prima e l\'ultima riga trovata sono in "first" '
                'e "last". Per le altre richiama search_document con {}.')
NO_TABLE = ("Nessuna tabella allegata (CSV, TSV, Excel, XML) in questa chat. Non dare cifre: "
            "di' alla persona che la tabella non si è potuta leggere.")
TABLE_NAME_REQUIRED = "Il nome indicato non identifica una sola tabella allegata. Usa il nome completo tra quelli disponibili."
NO_ENGINE = ("Il motore delle tabelle di Earendel non risponde ora. Non dare cifre: di' alla "
             "persona che la tabella non si è potuta interrogare.")
UNPREPARED = "Non riesco a preparare la tabella: {}. Dillo alla persona con queste parole e non dare cifre."
NOT_SAVED = "Non ho creato il file: il salvataggio nella chat non è riuscito."
FILE_CONFLICT = "Questo turno ha già creato {name}. La seconda scrittura non è stata eseguita."
UNAVAILABLE_FORMAT = ('Non ho creato il file: il formato {} non si può creare qui. Posso crearlo in PDF, Word (.docx), '
                      'Excel (.xlsx), EPUB, CSV, Markdown (.md) o testo (.txt).')
# Live test 2026-11-30, item 17: Markdown was saved as `the-lantern.epub`, which no reader opens. A binary
# format this tool has no writer for is never text under its name.
BINARY_FORMAT = ('Non ho creato il file: {} è un formato binario che questo strumento non sa scrivere. Un file così si fa '
                 'con un piccolo programma che Earendel scrive ed esegue: basta chiederlo così '
                 '(per esempio «crea un file {}»). Qui posso farlo in PDF, Word (.docx), Excel (.xlsx), PowerPoint (.pptx), '
                 'EPUB, CSV, Markdown (.md) o testo, compreso il codice sorgente.')
NO_PPTX = ('Non ho creato il file: PowerPoint (.pptx) non è disponibile qui. Posso fare la presentazione in PDF '
           '(una pagina per diapositiva, separate da una riga [pagebreak]) o in Word (.docx).')
PDF_UNREADABLE = 'Non ho creato il file: il PDF prodotto non si riapre con il suo testo.'
CREATED_NOTE = ('Il file {name} esiste ed è allegato alla risposta: non chiamare di nuovo write_file per questo file. '
                'Nella risposta metti questo link, che lo apre: [{name}]({link})')
REPLACED_NOTE = ('Il file {name} ha sostituito quello con lo stesso nome già in questa chat: la chat ha un solo {name}, '
                 'questo. Non chiamare di nuovo write_file per questo file. Nella risposta di\' che l\'hai aggiornato e '
                 'metti questo link, che lo apre: [{name}]({link})')
# What the tools answer the model and the person in the English app (2026-11-29), keyed by the Italian.
ENGLISH = {
    FILE_CONFLICT: "This turn already created {name}. The second write was not performed.",
    SINGLE_TOTAL_NOTE: 'The sums in "totals" are exact sums over one matching row: use them as they are.',
    TOTALS_NOTE: 'The sums in "totals" are exact sums over all {} rows found, the ones not shown included: use them as they are.',
    NO_ROWS_NOTE: 'No row found: no total computed, do not give numbers as computed from the file. '
                  'Columns: {}; to add up a column search for its name, with also to filter (for example a year).',
    MORE_NEXT: 'offset={} (the next ones) or last={} (the last ones)',
    MORE_FIRST: 'offset=0 (from the first)',
    PARTIAL_NOTE: 'Partial result: showing the rows found from {} to {} of {}. The first and the last row found are in "first" '
                  'and "last". For the others call search_document again with {}.',
    'Serve il testo da cercare.': 'The text to search for is needed.',
    'Nessun documento allegato da leggere in questa chat.': 'No attached document to read in this chat.',
    NO_TABLE: 'No attached table (CSV, TSV, Excel, XML) in this chat. Give no figures: tell the person the table could not be read.',
    TABLE_NAME_REQUIRED: "The given name does not identify a single attached table. Use its full name from the available tables.",
    NO_ENGINE: "Earendel's table engine is not answering now. Give no figures: tell the person the table could not be queried.",
    UNPREPARED: 'I cannot prepare the table: {}. Tell the person in these words and give no figures.',
    'Non ho creato il file: manca il contenuto completo.': 'I did not create the file: the complete content is missing.',
    "Non ho creato il file: manca l'utente della chat.": "I did not create the file: the chat's user is missing.",
    NOT_SAVED: 'I did not create the file: saving in the chat failed.',
    UNAVAILABLE_FORMAT: 'I did not create the file: the {} format cannot be made here. I can make it as PDF, Word (.docx), '
                        'Excel (.xlsx), EPUB, CSV, Markdown (.md) or text (.txt).',
    BINARY_FORMAT: 'I did not create the file: {} is a binary format this tool cannot write. Such a file is made by a short '
                   'program that Earendel writes and runs: just ask for it that way (for '
                   'example «make a {} file»). Here I can make it as PDF, Word (.docx), Excel (.xlsx), PowerPoint (.pptx), '
                   'EPUB, CSV, Markdown (.md) or text, source code included.',
    NO_PPTX: 'I did not create the file: PowerPoint (.pptx) is not available here. I can make the presentation as PDF '
             '(one page per slide, separated by a [pagebreak] line) or as Word (.docx).',
    PDF_UNREADABLE: 'I did not create the file: the PDF produced does not open again with its text.',
    CREATED_NOTE: 'The file {name} exists and is attached to the answer: do not call write_file again for this file. '
                  'Put this link, which opens it, in your answer: [{name}]({link})',
    REPLACED_NOTE: 'The file {name} replaced the one with the same name already in this chat: the chat has one {name}, '
                   'this one. Do not call write_file again for this file. In your answer say you updated it and '
                   'put this link, which opens it: [{name}]({link})',
    'Non ho creato niente: serve un nome di file, per esempio nota.txt.': 'I created nothing: a file name is needed, for example note.txt.',
    'Non ho creato niente: il testo è troppo lungo.': 'I created nothing: the text is too long.',
}


class FormatRefused(ValueError):
    """A format this tool does not write: the answer the person reads, whatever the model says next."""


def say(text):
    """`text` in Earendel's language: its English in English, the Italian as given otherwise."""
    return ENGLISH.get(text, text) if earendel_english() else text


class Tools:
    async def continue_in_workspace(self, __metadata__=None) -> str:
        """Prosegui la richiesta originale in un progetto locale se lo strumento per il singolo file non riesce a consegnarla.
        Scegli questa azione solo se la richiesta richiede strumenti di progetto o più file."""
        metadata = __metadata__ if isinstance(__metadata__, dict) else {}
        failed = metadata.get('earendel_writer_failure')
        chat, message = metadata.get('chat_id'), metadata.get('message_id')
        if not (metadata.get('earendel_workspace_eligible') is True and chat and message
                and isinstance(failed, dict) and failed.get('chat_id') == chat and failed.get('message_id') == message
                and failed.get('refused') in ('file_conflict', 'format')):
            return json.dumps({'ok': False, 'operation': 'continue_in_workspace', 'refused': 'unavailable'})
        metadata['earendel_workspace_requested'] = True
        return json.dumps({'ok': True, 'operation': 'continue_in_workspace', 'previous_refusal': failed['refused'],
                           'chat_id': chat, 'message_id': message})

    async def search_document(
        self,
        text: str,
        also: str | None = None,
        ignore_case: bool = True,
        offset: int = 0,
        last: int | None = None,
        where: str | None = None,
        __files__=None,
        __user__=None,
    ) -> str:
        """
        Cerca un testo esatto nei documenti allegati alla chat e conta le occorrenze, con le righe trovate. In una tabella dà anche le somme esatte delle colonne numeriche delle righe trovate. Usalo sempre per contare, elencare tutte le volte che compare qualcosa o sommare dati di un documento allegato: rispondi dal risultato, non contare a occhio.
        :param text: Il testo da cercare, per esempio il nome di una ditta o di una persona; in una tabella, il nome di una colonna prende tutte le righe
        :param also: Facoltativo: un secondo testo che deve stare sulla stessa riga, per esempio un anno come 2016
        :param ignore_case: Se ignorare maiuscole e minuscole (di solito sì)
        :param offset: Facoltativo: quante righe trovate saltare, per leggere il seguito di un risultato parziale
        :param last: Facoltativo: mostra solo le ultime N righe trovate
        :param where: Facoltativo, solo per le tabelle: tiene le righe che rispettano condizioni "colonna operatore valore" separate da ";", con = != > >= < <= e un numero, una data (gg/mm/aaaa o oggi) o un testo, per esempio "Importo > 100; Data < oggi"
        """
        if not isinstance(text, str) or not text.strip():
            return json.dumps({'error': say('Serve il testo da cercare.')})
        accessible = ACCESSIBLE_FILES
        if accessible is None:
            from open_webui.tools.builtin import _get_accessible_chat_files as accessible
        files = await accessible(chat_files(__files__), __user__)
        results = []
        for item, file in files:
            content = (file.data or {}).get('content') or ''
            name = item.get('name') or file.filename or ''
            # A table is searched on the file's own rows: the stored extraction may have split
            # them (Open WebUI's comma-only CSV loader, before serve.py replaced it).
            if earendel_tabular is not None and name.lower().endswith(TABLE_SUFFIXES):
                original = await asyncio.to_thread(original_text, file)
                table = original and await asyncio.to_thread(search_table, original, text, also, ignore_case, offset, last, where)
                if table:
                    results.append({'name': name, **table})
                    continue
            if content:
                found = await asyncio.to_thread(search_text, content, text, also, ignore_case, SEARCH_LINES, offset, last)
                results.append({'name': item.get('name') or file.filename, **found})
        if not results:
            return json.dumps({'error': say('Nessun documento allegato da leggere in questa chat.')}, ensure_ascii=False)
        summary = {'files': results, 'occurrences': sum(r['occurrences'] for r in results),
                   'lines_found': sum(r['lines_found'] for r in results),
                   'truncated': any(r['truncated'] for r in results)}
        notes = [f"{r['name']}: {r['note']}" for r in results if r.get('note')]
        if notes:
            summary['note'] = ' '.join(notes)
        return json.dumps(summary, ensure_ascii=False)

    async def query_table(
        self,
        sql: str | None = None,
        file: str | None = None,
        limit: int | None = None,
        __files__=None,
        __user__=None,
        __event_emitter__=None,
        __metadata__=None,
    ) -> str:
        """
        Risponde da una tabella allegata (CSV, TSV, Excel, XML) di qualunque dimensione senza leggerla tutta: senza sql dà colonne, tipi e prime righe; con sql esegue una SELECT (DuckDB) su tutte le righe e dà risultati esatti. Usalo per ogni totale, conteggio, classifica, filtro o raggruppamento per data su una tabella, e rispondi dal risultato. Se c'è una colonna di valuta, filtra o raggruppa per valuta; se il risultato porta un avviso, riferiscilo.
        :param sql: Una SELECT sulla tabella t (in un Excel, sui nomi dei fogli dati dalla scheda), nomi di colonna tra virgolette doppie, per esempio SELECT "Cliente", sum("Importo") FROM t GROUP BY ALL ORDER BY 2 DESC LIMIT 10; date: "Scadenza" < oggi() - INTERVAL 90 DAY
        :param file: Nome del file per una SELECT con più tabelle allegate. Senza SQL e senza nome mostra la prima scheda.
        :param limit: Facoltativo: quante righe mostrare, al massimo 200
        """
        accessible = ACCESSIBLE_FILES
        if accessible is None:
            from open_webui.tools.builtin import _get_accessible_chat_files as accessible
        found = [(item, f) for item, f in await accessible(chat_files(__files__), __user__)
                 if earendel_tabular is not None and earendel_tabular.is_table_name(item.get('name') or f.filename or '')]
        if not found:
            return json.dumps({'error': say(NO_TABLE)}, ensure_ascii=False)
        names = [item.get('name') or f.filename for item, f in found]
        wanted = (file or '').strip().casefold()
        index = 0
        if not wanted and len(names) > 1 and isinstance(sql, str) and sql.strip():
            return json.dumps({'error': say(TABLE_NAME_REQUIRED), 'available_tables': names}, ensure_ascii=False)
        if wanted:
            matches = [i for i, name in enumerate(names) if wanted == name.casefold()]
            if not matches and not earendel_tabular.is_table_name(wanted):
                matches = [i for i, name in enumerate(names) if wanted in name.casefold()]
            if len(matches) != 1:
                return json.dumps({'error': say(TABLE_NAME_REQUIRED), 'available_tables': names}, ensure_ascii=False)
            index = matches[0]
        name, chosen = names[index], found[index][1]
        path = await asyncio.to_thread(stored_path, chosen)
        ask = HOST_TABLE or earendel_tabular.host_table
        sql = sql.strip() if isinstance(sql, str) else ''
        result = await asyncio.to_thread(ask, path, name, sql or None, limit)
        if not isinstance(result, dict):
            return json.dumps({'error': say(NO_ENGINE)}, ensure_ascii=False)
        chat_id = (__metadata__ or {}).get('chat_id') if isinstance(__metadata__, dict) else None
        if result.get('ok'):
            # The figures the answer may quote (earendel_tabular.guarded_answer, the filter's outlet).
            earendel_tabular.remember_figures(chat_id, json.dumps(result.get('rows', [])) + result.get('card_text', ''), result=bool(sql))
            if result.get('warning'):
                earendel_tabular.remember_warning(chat_id, result['warning'])
            if sql:
                earendel_tabular.remember_result(chat_id, sql, result.get('columns'), result.get('rows'))
        if sql and __event_emitter__ is not None:
            # The person sees the query the figures come from.
            await __event_emitter__({'type': 'status', 'data': {'description': earendel_tabular.query_line(name, sql[:300]), 'done': True}})
        if not result.get('ok') and result.get('reason') not in (None, 'query_failed'):
            # Not prepared (unreadable, too large…): the person reads why, and no figure is given.
            return json.dumps({'error': say(UNPREPARED).format(result.get('detail') or result.get('reason'))}, ensure_ascii=False)
        if not sql and result.get('ok'):
            result = {'ok': True, 'card': result.get('card_text', '')}
        result['file'] = name
        if len(names) > 1:
            result['other_tables'] = [n for n in names if n != name]
        return json.dumps(result, ensure_ascii=False)

    async def write_file(
        self,
        path: str | None = None,
        content: str | None = None,
        __user__=None,
        __metadata__=None,
        __event_emitter__=None,
        __messages__=None,
        __files__=None,
    ) -> str:
        """
        Crea un file nella chat, pronto da aprire e scaricare. Usalo ogni volta che serve creare, salvare o esportare un file, di qualunque tipo.
        :param path: Solo per TXT esatto da blocco ometti questo argomento; negli altri casi nome del file, per esempio nota.txt, relazione.pdf, dati.xlsx o codice/script.py; per cambiare un file già creato in questa chat usa lo stesso nome: lo sostituisce
        :param content: Il contenuto completo. Solo per esportazione TXT esatta da blocco, ometti questo argomento: il testo è già nella richiesta. Negli altri casi è obbligatorio. Per pdf, docx, pptx ed epub scrivi il testo in Markdown (# titoli, **grassetto**, *corsivo*, - elenchi e 1. elenchi numerati, tabelle | a | b |, [testo](link), ``` per il codice, una riga --- per una linea, una riga [pagebreak] per una nuova pagina o diapositiva): il file vero lo crea lo strumento. Per le note di una diapositiva aggiungi «Note:» dopo il testo. In epub ogni titolo ## è un capitolo. In pptx ogni titolo ## è una diapositiva, ### un sottotitolo su di essa. Per xlsx e csv righe CSV o una tabella Markdown; in xlsx numeri, importi, percentuali e date restano numeri, una cella che inizia con = è una formula (per esempio =SUM(B2:B6) per un totale) e ogni tabella sotto un proprio titolo # diventa un foglio con quel nome.
        """
        metadata = __metadata__ if isinstance(__metadata__, dict) else {}
        supplied = metadata.get('earendel_file_contract')
        source = metadata.get('earendel_skill_request')
        original = requested_file({'messages': __messages__ or []})
        original_skill = original if original and original.get('skill_id') else None
        skill = requested_file({'user_message': source}) if isinstance(source, str) else original
        if skill and not skill.get('skill_id'):
            skill = None
        # The original frontend request remains in model messages. A supplied
        # source/contract cannot downgrade it to generic arbitrary HTML. TXT
        # intentionally has a sanitized model message, so its trusted bound
        # source remains necessary when no original skill is recognizable.
        guarded = original_skill is not None or skill is not None or (isinstance(supplied, dict) and 'skill_id' in supplied)
        def denied(reason):
            return json.dumps({'ok': False, 'operation': 'write_file', 'skill_error': reason})
        def remember_refusal(reason):
            if metadata.get('earendel_workspace_eligible') is True:
                metadata['earendel_writer_failure'] = {'chat_id': metadata['chat_id'], 'message_id': metadata['message_id'],
                                                       'refused': reason}

        def completed(result):
            metadata.pop('earendel_writer_failure', None)
            if guarded and skill['skill_id'] == FRONTEND_ID:
                metadata['earendel_frontend_written'] = {
                    'chat_id': metadata['chat_id'], 'message_id': metadata['message_id'],
                    'skill_id': skill['skill_id'], 'skill_version': skill['skill_version']}
            return result
        if guarded:
            if (not skill or skill.get('skill_error') or skill != supplied
                    or (original_skill is not None and original_skill != skill)
                    or (skill.get('skill_id') == FRONTEND_ID and original is not None and original_skill != skill)
                    or not metadata.get('chat_id') or not metadata.get('message_id') or not field(__user__, 'id')):
                return denied('permission_denied')
            # Binding is from authenticated request context, never a model
            # verdict or a shortened payload. Explicit substitutions still fail.
            if path is None:
                path = skill['name']
            if skill['skill_id'] == SKILL_ID and content is None:
                content = skill['content']
            if path != skill['name'] or (skill['skill_id'] == SKILL_ID and content != skill['content']):
                return denied('input_mismatch')
        if not isinstance(path, str) or not isinstance(content, str):
            return denied('input_mismatch') if guarded else say('Non ho creato il file: manca il contenuto completo.')
        # No refusal from the wording of the person's message: the model's call is the request in a
        # generic turn (live 2026-11-29: «scrivermi ora il pdf» was refused three times while the router
        # was unavailable, and the model told the person to ask again). Skill turns stay bound above.
        user_id = field(__user__, "id")
        if not user_id:
            return say("Non ho creato il file: manca l'utente della chat.")
        chat_id = str(metadata.get('chat_id') or '')
        message_id = str(metadata.get('message_id') or metadata.get('assistant_message_id') or '')
        picture = None
        if path.strip().lower().endswith(".pptx"):
            picture = await presentation_picture(__files__, __user__, __messages__)
            if isinstance(picture, (str, os.PathLike)):
                try:
                    with open(picture, 'rb') as image:
                        picture = io.BytesIO(image.read())
                except OSError:
                    picture = None
        # Reserve before rendering: office formats may embed a creation time, so an exact retry
        # must replay the original bytes instead of rendering a new document to compare them.
        identity = (output_name(path), hashlib.sha256(content.encode(errors="surrogatepass")).digest(),
                    hashlib.sha256(picture.getbuffer()).digest() if picture is not None else None,
                    hashlib.sha256(json.dumps(skill, sort_keys=True).encode()).digest() if guarded else None)
        scope = (user_id, chat_id, message_id)
        key = (*scope, 'file-action') if message_id and supplied else (*scope, identity)
        state, info = reserve_write(key)
        if state != "own":
            saved = await info if state == "wait" else info
            if saved is None:
                return denied('storage_failed') if guarded else say(NOT_SAVED)
            confirmed_identity, result = saved
            if identity == confirmed_identity:
                return completed(result)
            if guarded:
                return denied('input_mismatch')
            receipt = json.loads(result)
            remember_refusal('file_conflict')
            return json.dumps({'ok': False, 'operation': 'write_file', 'refused': 'file_conflict',
                               'message': say(FILE_CONFLICT).format(name=receipt['file']['name']),
                               'confirmed': {'file': receipt['file'], 'sha256': receipt['sha256']}}, ensure_ascii=False)
        try:
            if guarded and skill['skill_id'] == FRONTEND_ID:
                name, payload = skill['name'], render_prototype(content, skill)
            else:
                name, payload = prepare(path, content, picture=picture)
        except FormatRefused as error:
            fail_write(key)
            remember_refusal('format')
            return json.dumps({'ok': False, 'operation': 'write_file', 'refused': 'format', 'message': str(error)},
                              ensure_ascii=False)
        except ValueError as error:
            fail_write(key)
            return denied('invalid_design') if guarded and skill['skill_id'] == FRONTEND_ID else str(error)
        except BaseException:
            fail_write(key)
            raise
        # The same name written again in this chat replaces the file the tool made before (live
        # 2026-11-30: «make the total bold» gave a second invoice.pdf beside the first): one file, the latest.
        try:
            earlier = None if guarded or not chat_id else await earlier_file(chat_id, user_id, name)
            file_id = await replace(earlier, name, payload) if earlier else await store(name, payload, __user__)
        except asyncio.CancelledError:
            fail_write(key)
            raise
        except Exception:
            fail_write(key)
            return denied('storage_failed') if guarded else say(NOT_SAVED)
        card = {
            "type": "file",
            "id": file_id,
            "name": name,
            "size": len(payload),
            "content_type": mimetypes.guess_type(name)[0] or "application/octet-stream",
        }
        # The model reads that the file exists and how the person opens it, so it links it and stops
        # retrying (live 2026-11-29: three calls for one PDF). The loader opens this link in the app.
        link = f"/api/v1/files/{file_id}/content"
        opened = {} if guarded else {'link': link, 'note': say(REPLACED_NOTE if earlier else CREATED_NOTE).format(name=name, link=link)}
        if earlier:
            opened['replaced'] = True
        result = json.dumps({'ok': True, 'operation': 'write_file', 'file': card,
                             'sha256': hashlib.sha256(payload).hexdigest(), **opened,
                             **({'skill_id': skill['skill_id'], 'skill_version': skill['skill_version']} if guarded else {})}, ensure_ascii=False)
        finish_write(key, (identity, result))
        if __event_emitter__ and not guarded:
            await __event_emitter__({"type": "files", "data": {"files": [card]}})
        return completed(result)


def reserve_write(key):
    with WRITE_GUARD:
        if key in WRITTEN:
            return "done", WRITTEN[key]
        if key in IN_FLIGHT:
            future = asyncio.get_running_loop().create_future()
            IN_FLIGHT[key].append(future)
            return "wait", future
        IN_FLIGHT[key] = []
        return "own", None


def finish_write(key, saved):
    with WRITE_GUARD:
        WRITTEN[key] = saved
        waiters = IN_FLIGHT.pop(key, [])
    for future in waiters:
        if not future.done():
            future.set_result(saved)


def fail_write(key):
    with WRITE_GUARD:
        waiters = IN_FLIGHT.pop(key, [])
    for future in waiters:
        if not future.done():
            future.set_result(None)


def field(value, key: str) -> str:
    if isinstance(value, dict):
        return str(value.get(key) or "")
    return str(getattr(value, key, "") or "")


def output_name(path: str) -> str:
    return path.strip().replace("\\", "/").split("/")[-1].strip()


def prepare(path: str, content: str, picture=None) -> tuple[str, bytes]:
    name = output_name(path)
    if not name or name in (".", "..") or "\x00" in name or len(name) > 180:
        raise ValueError(say("Non ho creato niente: serve un nome di file, per esempio nota.txt."))
    if len(content) > MAX_CHARS:
        raise ValueError(say("Non ho creato niente: il testo è troppo lungo."))
    suffix = name[name.rfind(".") :].lower() if "." in name else ""
    payload = render(suffix, content, name, picture)
    if not payload:
        payload = b"\n"
    if suffix == ".pdf" and not pdf_readable(payload, content):
        raise ValueError(say(PDF_UNREADABLE))
    return name, payload


# Marks a file this tool stored, so that only its own files are ever replaced (never a person's upload).
WRITTEN_MARK = 'earendel_written'


async def earlier_file(chat_id: str, user_id: str, name: str):
    """The id of the latest file named `name` this tool wrote in this chat for this person, or None.
    Read from the saved chat: the files attached to its answers, each checked in Open WebUI's files."""
    try:
        from open_webui.models.chats import Chats
        from open_webui.models.files import Files
        chat = await Chats.get_chat_by_id(chat_id)
        if chat is None or str(getattr(chat, 'user_id', '')) != user_id:
            return None
        messages = (((chat.chat or {}).get('history') or {}).get('messages') or {}).values()
        found = sorted(((message.get('timestamp') or 0, item['id']) for message in messages
                        if isinstance(message, dict) and message.get('role') == 'assistant'
                        for item in message.get('files') or []
                        if isinstance(item, dict) and item.get('type') == 'file' and item.get('name') == name and item.get('id')),
                       reverse=True)
        for _when, file_id in found:
            file = await Files.get_file_by_id(file_id)
            if file is not None and str(file.user_id) == user_id and (file.meta or {}).get(WRITTEN_MARK):
                return file_id
    except Exception:
        return None
    return None


async def replace(file_id: str, name: str, payload: bytes) -> str:
    """The stored bytes of the earlier file `file_id` replaced by `payload`; its id stays, so every link
    and card of it in the chat opens the latest."""
    from open_webui.models.files import Files
    from open_webui.storage.provider import Storage

    file = await Files.get_file_by_id(file_id)
    if file is None:
        raise RuntimeError("File to replace is gone")
    Storage.upload_file(io.BytesIO(payload), os.path.basename(file.path), {"OpenWebUI-File-Id": file_id})
    await Files.update_file_metadata_by_id(file_id, {"size": len(payload), "name": name})
    return file_id


async def store(name: str, payload: bytes, user) -> str:
    from open_webui.models.files import FileForm, Files
    from open_webui.storage.provider import Storage

    file_id = str(uuid.uuid4())
    stored_name = f"{file_id}_{name}"
    _contents, file_path = Storage.upload_file(
        io.BytesIO(payload),
        stored_name,
        {
            "OpenWebUI-User-Email": field(user, "email"),
            "OpenWebUI-User-Id": field(user, "id"),
            "OpenWebUI-User-Name": field(user, "name"),
            "OpenWebUI-File-Id": file_id,
        },
    )
    inserted = await Files.insert_new_file(
        field(user, "id"),
        FileForm(
            id=file_id,
            filename=name,
            path=file_path,
            data={},
            meta={
                "name": name,
                "content_type": mimetypes.guess_type(name)[0] or "application/octet-stream",
                "size": len(payload),
                WRITTEN_MARK: True,
            },
        ),
    )
    if not inserted:
        raise RuntimeError("File registration failed")
    return file_id


# Formats with no writer here: a plain answer, never text saved under a binary name.
NOT_MADE_HERE = ('.doc', '.xls', '.ppt', '.key', '.pages', '.numbers', '.odt', '.ods', '.odp')
# Binary formats with no writer here: pictures, sound, video, archives, databases, ebooks other than EPUB,
# fonts, compiled and data files. Every other name is text and is written as given (.tex, .sql, .svg…).
BINARY_SUFFIXES = frozenset((
    '.png', '.jpg', '.jpeg', '.gif', '.webp', '.bmp', '.tif', '.tiff', '.heic', '.ico', '.psd', '.ai', '.sketch',
    '.mp3', '.wav', '.ogg', '.flac', '.m4a', '.aiff', '.aif', '.mid', '.midi',
    '.mp4', '.m4v', '.mov', '.webm', '.avi', '.mkv',
    '.zip', '.tar', '.gz', '.tgz', '.bz2', '.xz', '.7z', '.rar', '.dmg', '.iso', '.pkg',
    '.sqlite', '.sqlite3', '.db', '.mdb', '.accdb', '.parquet', '.feather', '.npy', '.npz', '.pkl', '.pickle', '.h5', '.hdf5',
    '.mobi', '.azw', '.azw3', '.ttf', '.otf', '.woff', '.woff2',
    '.bin', '.exe', '.dll', '.so', '.dylib', '.o', '.a', '.class', '.jar', '.pyc', '.wasm', '.app'))


def render(suffix: str, content: str, name: str = "", picture=None) -> bytes:
    if suffix == ".pdf":
        return pdf_bytes(content)
    if suffix == ".docx":
        return docx_bytes(content, os.path.splitext(name)[0])
    if suffix == ".xlsx":
        return xlsx_bytes(content, os.path.splitext(name)[0])
    if suffix == ".pptx":
        return pptx_bytes(content, picture)
    if suffix == ".csv" and md_rows(content):
        out = io.StringIO()
        csv.writer(out, lineterminator="\n").writerows(md_rows(content))
        return out.getvalue().encode("utf-8")
    if suffix == ".epub":
        return epub_bytes(content)
    if suffix in NOT_MADE_HERE:
        raise FormatRefused(say(UNAVAILABLE_FORMAT).format(suffix))
    if suffix in BINARY_SUFFIXES:
        raise FormatRefused(say(BINARY_FORMAT).format(suffix, suffix))
    return content.encode("utf-8")


def inline(text: str) -> str:
    """Markdown's inline marks taken away: **bold**, __bold__, `code`, [text](link), ![alt](image)."""
    text = re.sub(r'!\[([^\]]*)\]\([^)]*\)', r'\1', text)
    text = re.sub(r'\[([^\]]+)\]\(([^)]+)\)', r'\1 (\2)', text)
    text = re.sub(r'(\*\*|__)(.+?)\1', r'\2', text)
    text = re.sub(r'(?<![\w*])\*(?=\S)(.+?)(?<=\S)\*(?![\w*])', r'\1', text)
    # Arrows and ticks have no glyph in the PDF's WinAnsi fonts.
    for sign, plain in (('→', '->'), ('←', '<-'), ('⇒', '=>'), ('✓', 'v'), ('✔', 'v'), ('✗', 'x')):
        text = text.replace(sign, plain)
    return text.replace('`', '')


# A new page (or slide) only where the model asks for one with a line of its own; a --- line is a rule, as in
# any Markdown (acceptance 2026-11-30, case 2: three --- separators made a one-page invoice four pages).
PAGE_BREAK = re.compile(r'\[\s*page\s*break\s*\]', re.I)


def md_blocks(text: str) -> list:
    """The content as blocks: ('h1'|'h2'|'h3', text), ('item', '• text'), ('row', cells), ('break', '') for a
    [pagebreak] line, ('rule', '') for a ---, *** or ___ line, ('text', line). The model writes Markdown or
    plain text; both read the same way."""
    blocks = []
    for raw in text.replace('\r\n', '\n').split('\n'):
        line = raw.rstrip()
        bare = line.strip()
        if PAGE_BREAK.fullmatch(bare):
            blocks.append(('break', ''))
            continue
        if re.fullmatch(r'-{3,}|\*{3,}|_{3,}', bare):
            blocks.append(('rule', ''))
            continue
        heading = re.match(r'(#{1,6})\s+(.*)', bare)
        if heading:
            blocks.append((f'h{min(len(heading.group(1)), 3)}', inline(heading.group(2).rstrip('#').strip())))
            continue
        if len(bare) > 1 and bare.startswith('|') and bare.endswith('|'):
            cells = [cell.strip() for cell in bare[1:-1].split('|')]
            if not all(re.fullmatch(r':?-{2,}:?', cell) for cell in cells):
                blocks.append(('row', [inline(cell) for cell in cells]))
            continue
        item = re.match(r'([-*+])\s+(.*)', bare)
        if item:
            blocks.append(('item', '\u2022 ' + inline(item.group(2))))
            continue
        blocks.append(('text', inline(line) if bare else ''))
    return blocks


def md_rows(text: str) -> list:
    """The rows of the Markdown tables in the content (header included), or []."""
    return [value for kind, value in md_blocks(text) if kind == 'row']


# Inline Markdown as runs: (text, bold, italic, code, link). Live 2026-11-30: «make the total bold» could
# not happen because every mark was taken away before the file was written.
INLINE = re.compile(
    r'!\[(?P<alt>[^\]]*)\]\([^)]*\)'
    r'|\[(?P<label>[^\]]+)\]\((?P<url>[^)\s]+)\)'
    r'|`(?P<code>[^`]+)`'
    r'|\*\*(?P<b1>.+?)\*\*|(?<!\w)__(?P<b2>.+?)__(?!\w)'
    r'|(?<![\w*])\*(?=\S)(?P<i1>.+?)(?<=\S)\*(?![\w*])|(?<![\w_])_(?=\S)(?P<i2>.+?)(?<=\S)_(?![\w_])')


def md_runs(text: str, bold=False, italic=False, link=None) -> list:
    """`text` as runs (text, bold, italic, code, link), the marks taken away; nested marks add up."""
    runs, at = [], 0
    for match in INLINE.finditer(text):
        if match.start() > at:
            runs.append((text[at:match.start()], bold, italic, False, link))
        group = next(name for name in ('alt', 'label', 'code', 'b1', 'b2', 'i1', 'i2') if match.group(name) is not None)
        value = match.group(group)
        if group == 'alt':
            if value:
                runs.append((value, bold, italic, False, link))
        elif group == 'label':
            runs.extend(md_runs(value, bold, italic, match.group('url')))
        elif group == 'code':
            runs.append((value, bold, italic, True, link))
        elif group in ('b1', 'b2'):
            runs.extend(md_runs(value, True, italic, link))
        else:
            runs.extend(md_runs(value, bold, True, link))
        at = match.end()
    if at < len(text):
        runs.append((text[at:], bold, italic, False, link))
    return [run for run in runs if run[0]]


def plain(runs: list) -> str:
    return ''.join(run[0] for run in runs)


TABLE_ROW = re.compile(r'\|.*\|')
RULE_ROW = re.compile(r':?-{1,}:?')


def md_document(text: str) -> list:
    """The content as a document for PDF and Word: ('heading', level, runs), ('lines', [runs, ...]) for a
    paragraph whose line breaks are kept, ('item', level, label or None, runs), ('table', rows, aligns)
    with rows of Markdown cell text and aligns 'L'|'R'|'C'|None per column, ('code', text), ('rule',) for
    a ---, *** or ___ line, ('break',) for a [pagebreak] line (a new page, as the tool's description says)."""
    blocks, lines, para = [], text.replace('\r\n', '\n').split('\n'), []

    def close():
        if para:
            blocks.append(('lines', list(para)))
            para.clear()

    index = 0
    while index < len(lines):
        raw = lines[index].rstrip()
        bare = raw.strip()
        index += 1
        fence = re.match(r'(```|~~~)', bare)
        if fence:
            close()
            code = []
            while index < len(lines) and not lines[index].strip().startswith(fence.group(1)):
                code.append(lines[index].rstrip())
                index += 1
            index += 1
            blocks.append(('code', '\n'.join(code)))
            continue
        if not bare:
            close()
            continue
        if PAGE_BREAK.fullmatch(bare):
            close()
            blocks.append(('break',))
            continue
        if re.fullmatch(r'(-\s*){3,}|(\*\s*){3,}|(_\s*){3,}', bare):
            close()
            blocks.append(('rule',))
            continue
        heading = re.match(r'(#{1,6})\s+(.*)', bare)
        if heading:
            close()
            blocks.append(('heading', len(heading.group(1)), md_runs(heading.group(2).rstrip('#').strip())))
            continue
        if TABLE_ROW.fullmatch(bare) and len(bare) > 1:
            close()
            rows, aligns = [], None
            index -= 1
            while index < len(lines) and TABLE_ROW.fullmatch(lines[index].strip()) and len(lines[index].strip()) > 1:
                cells = [cell.strip() for cell in re.split(r'(?<!\\)\|', lines[index].strip()[1:-1])]
                index += 1
                if all(RULE_ROW.fullmatch(cell) for cell in cells) and any('-' in cell for cell in cells):
                    aligns = [('C' if c.startswith(':') and c.endswith(':') else 'R' if c.endswith(':')
                               else 'L' if c.startswith(':') else None) for c in cells]
                    continue
                rows.append([cell.replace('\\|', '|') for cell in cells])
            if rows:
                blocks.append(('table', rows, aligns))
            continue
        item = re.match(r'([ \t]*)([-*+]|\d{1,3}[.)])\s+(.*)', raw)
        if item:
            close()
            depth = len(item.group(1).replace('\t', '    '))
            marker = item.group(2)
            blocks.append(('item', 1 if depth >= 2 else 0, None if marker in '-*+' else marker, md_runs(item.group(3).strip())))
            continue
        para.append(md_runs(bare))
    close()
    return blocks


NUMBER = re.compile(r'[-+(]?\s*(?:[€$£]|EUR|USD|GBP|CHF)?\s*[-+]?\d[\d.,\' \u00a0]*\s*(?:%|[€$£]|EUR|USD|GBP|CHF)?\)?', re.I)


def numeric(text: str) -> bool:
    """A table cell that is an amount, a count or a percentage (right-aligned in a table)."""
    text = text.strip()
    return bool(text) and bool(NUMBER.fullmatch(text)) and any(c.isdigit() for c in text)


def column_aligns(rows: list, aligns) -> list:
    """Each column's alignment: the Markdown separator row's when it gives one, right for numbers."""
    width = max(len(row) for row in rows)
    out = []
    for column in range(width):
        given = aligns[column] if aligns and column < len(aligns) else None
        if given:
            out.append(given)
            continue
        values = [plain(md_runs(row[column])) for row in rows[1:] if column < len(row) and row[column].strip()]
        out.append('R' if values and all(numeric(value) for value in values) else 'L')
    return out


# The PDF's fonts: macOS's own TrueType Arial and Courier New (in /System/Library/Fonts/Supplemental on
# macOS 27 on the development Mac; the core fonts stand in when missing), embedded as subsets; Arial Unicode for signs Arial lacks (arrows, ticks).
FONT_DIR = '/System/Library/Fonts/Supplemental'
PDF_FONTS = {'Body': {'': 'Arial.ttf', 'B': 'Arial Bold.ttf', 'I': 'Arial Italic.ttf', 'BI': 'Arial Bold Italic.ttf'},
             'Mono': {'': 'Courier New.ttf', 'B': 'Courier New Bold.ttf', 'I': 'Courier New Italic.ttf',
                      'BI': 'Courier New Bold Italic.ttf'}}
PDF_SIGNS = 'Arial Unicode.ttf'
PDF_HEADING = {1: 20, 2: 16, 3: 13.5}
# A heading that asks for a table of contents (or a [TOC] line): the real one, with page numbers, goes there.
TOC_HEADINGS = {'contents', 'table of contents', 'indice', 'sommario', 'indice dei contenuti'}


def fpdf_markdown(runs: list, base_bold=False) -> str:
    """Runs in fpdf2's own inline marks (**bold**, __italic__, [text](link)); its other marks escaped."""
    out = []
    for text, bold, italic, _code, link in runs:
        text = re.sub(r'(\*\*|__|~~|--)', r'\\\1', text)
        if link and not re.search(r'[()\s]', link) and not re.search(r'[\[\]]', text):
            text = f'[{text}]({link})'
        elif link and link != text:
            text = f'{text} ({link})'
        if italic:
            text = f'__{text}__'
        if bold and not base_bold:
            text = f'**{text}**'
        out.append(text)
    return ''.join(out)


def pdf_bytes(text: str) -> bytes:
    """A4 pages from the Markdown with the bundle's fpdf2: headings in sizes, bold and italic inside the
    text, bullet and numbered lists (one level nested), tables drawn as tables, code in a monospaced
    face, horizontal rules, links, page numbers; a [pagebreak] line starts a new page. Without fpdf2, the plain
    writer below (text, headings, rows)."""
    try:
        from fpdf import FPDF
        from fpdf.fonts import FontFace
    except ImportError:
        return pdf_plain(text)
    import logging
    logging.getLogger('fpdf').setLevel(logging.ERROR)

    class Document(FPDF):
        def footer(self):
            self.set_y(-12)
            self.set_font(body, '', 8)
            self.set_text_color(110)
            self.cell(0, 5, f'{self.page_no()} / {{nb}}', align='C')
            self.set_text_color(0)

    pdf = Document(format='A4')
    pdf.set_margins(20, 18, 20)
    pdf.set_auto_page_break(True, margin=18)
    pdf.set_title('')
    fonts = {family: {style: f'{FONT_DIR}/{name}' for style, name in styles.items()} for family, styles in PDF_FONTS.items()}
    if all(os.path.isfile(path) for styles in fonts.values() for path in styles.values()):
        for family, styles in fonts.items():
            for style, path in styles.items():
                pdf.add_font(family, style, path)
        body, mono = 'Body', 'Mono'
        if os.path.isfile(f'{FONT_DIR}/{PDF_SIGNS}'):
            pdf.add_font('Signs', '', f'{FONT_DIR}/{PDF_SIGNS}')
            pdf.set_fallback_fonts(['Signs'], exact_match=False)
        clean = lambda value: value
    else:  # Not macOS: the PDF core fonts, whose WinAnsi encoding still has «€», accents and quotes.
        body, mono = 'helvetica', 'courier'
        pdf.core_fonts_encoding = 'windows-1252'
        clean = lambda value: inline_signs(value).encode('cp1252', 'replace').decode('cp1252')
    blocks = md_document(text)

    def natural_widths(rows, count):
        natural = []
        for column in range(count):
            widest = 0
            for number, row in enumerate(rows):
                pdf.set_font(body, 'B' if number == 0 else '', 10)
                widest = max(widest, pdf.get_string_width(clean(plain(md_runs(row[column])))))
            natural.append(widest + 4.5)
        return natural

    # A table that is the page's content (the one table, of four rows or more, little text around it: a
    # month's calendar, a timetable, a planner; not an invoice's lines) takes the page's width and height (live 2026-11-30, item 39: a calendar grid in
    # the top quarter of an A4 page), and a landscape page when its columns do not fit across a portrait one.
    tables = [i for i, b in enumerate(blocks) if b[0] == 'table']
    prose = (sum(len(plain(runs)) for b in blocks if b[0] == 'lines' for runs in b[1])
             + sum(len(plain(b[3])) for b in blocks if b[0] == 'item') + sum(len(b[1]) for b in blocks if b[0] == 'code'))
    main_table = tables[0] if len(tables) == 1 and len(blocks[tables[0]][1]) >= 5 and prose <= 600 else None
    orientation = 'P'
    if main_table is not None:
        rows = blocks[main_table][1]
        count = max(len(row) for row in rows)
        rows = [row + [''] * (count - len(row)) for row in rows]
        if sum(natural_widths(rows, count)) > pdf.w - pdf.l_margin - pdf.r_margin:
            orientation = 'L'
    pdf.add_page(orientation=orientation)
    width = pdf.w - pdf.l_margin - pdf.r_margin

    def gap(mm):
        if pdf.get_y() > pdf.t_margin + 0.5:
            pdf.ln(mm)

    # Every heading is an entry of the PDF's outline (bookmarks); a contents heading or a [TOC] line gets
    # fpdf2's own table of contents with page numbers and links, in place of the list written under it
    # (live 2026-11-30, item 40: a bullet list, no page numbers, no outline).
    top = min([b[1] for b in blocks if b[0] == 'heading'] or [1])
    previous, contents_done, skip_items = -1, False, False

    def is_contents(block):
        if block[0] == 'heading':
            return plain(block[2]).strip().rstrip(':').strip().lower() in TOC_HEADINGS
        return block[0] == 'lines' and len(block[1]) == 1 and plain(block[1][0]).strip().upper() == '[TOC]'

    def place_contents(index):
        from fpdf.fonts import TextStyle
        from fpdf.outline import TableOfContents
        entries = sum(1 for b in blocks[index + 1:] if b[0] == 'heading')
        room = pdf.h - pdf.b_margin - pdf.get_y()
        need = entries * 6.5 - room
        pages = 1 + (max(0, int(need // (pdf.h - pdf.t_margin - pdf.b_margin)) + 1) if need > 0 else 0)
        toc = TableOfContents(text_style=TextStyle(font_family=body, font_size_pt=11), level_indent=6, line_spacing=1.6)
        pdf.insert_toc_placeholder(toc.render_toc, pages=pages)

    for index, block in enumerate(blocks):
        kind = block[0]
        pdf.set_x(pdf.l_margin)
        if skip_items and kind == 'item':
            continue
        skip_items = False
        if not contents_done and is_contents(block):
            contents_done = True
            if kind == 'heading':
                size = PDF_HEADING.get(block[1], 12)
                gap(size * 0.35)
                pdf.set_font(body, 'B', size)
                pdf.multi_cell(0, size * 0.48, clean(fpdf_markdown(block[2], base_bold=True)), markdown=True, align='L',
                               new_x='LMARGIN', new_y='NEXT')
                pdf.ln(size * 0.15)
            pdf.set_font(body, '', 11)
            place_contents(index)
            skip_items = True
            continue
        if kind == 'break':
            if pdf.get_y() > pdf.t_margin + 0.5:
                pdf.add_page()
        elif kind == 'heading':
            size = PDF_HEADING.get(block[1], 12)
            pdf.set_font(body, 'B', size)
            heading = clean(fpdf_markdown(block[2], base_bold=True))
            height = pdf.multi_cell(0, size * 0.48, heading, markdown=True, align='L', dry_run=True, output='HEIGHT')
            next_line = 5.6 if index + 1 < len(blocks) and blocks[index + 1][0] != 'break' else 0
            if pdf.get_y() > pdf.t_margin + 0.5 and pdf.will_page_break(size * 0.5 + height + next_line):
                pdf.add_page()
            else:
                gap(size * 0.35)
            level = min(block[1] - top, previous + 1)
            pdf.start_section(clean(plain(block[2]).strip()) or ' ', level)
            previous = level
            pdf.multi_cell(0, size * 0.48, heading, markdown=True, align='L',
                           new_x='LMARGIN', new_y='NEXT')
            pdf.ln(size * 0.15)
        elif kind == 'lines':
            pdf.set_font(body, '', 11)
            for runs in block[1]:
                pdf.multi_cell(0, 5.6, clean(fpdf_markdown(runs)), markdown=True, align='L', new_x='LMARGIN', new_y='NEXT')
            pdf.ln(2.2)
        elif kind == 'item':
            _, level, label, runs = block
            pdf.set_font(body, '', 11)
            left = pdf.l_margin
            indent = 4 + 6 * level
            mark = label or ('•' if level == 0 else '–')
            pdf.set_x(left + indent)
            pdf.cell(7, 5.6, clean(mark))
            pdf.set_left_margin(left + indent + 7)
            pdf.multi_cell(0, 5.6, clean(fpdf_markdown(runs)), markdown=True, align='L', new_x='LMARGIN', new_y='NEXT')
            pdf.set_left_margin(left)
            pdf.ln(0.8)
        elif kind == 'code':
            pdf.set_font(mono, '', 9)
            pdf.set_fill_color(242, 242, 242)
            pdf.multi_cell(0, 4.6, clean(block[1]) or ' ', fill=True, align='L', new_x='LMARGIN', new_y='NEXT', padding=2)
            pdf.ln(2.2)
        elif kind == 'rule':
            gap(1.5)
            y = pdf.get_y()
            pdf.set_draw_color(170)
            pdf.line(pdf.l_margin, y, pdf.w - pdf.r_margin, y)
            pdf.set_draw_color(0)
            pdf.ln(3)
        elif kind == 'table':
            rows, aligns = block[1], column_aligns(block[1], block[2])
            count = len(aligns)
            rows = [row + [''] * (count - len(row)) for row in rows]
            natural = natural_widths(rows, count)
            sizes = fit_columns(natural, width)
            pdf.set_font(body, '', 10)
            gap(1)
            tall = None
            if index == main_table:
                # The whole width, in equal columns when each fits its share, else in proportion; the body rows share the height the page has left
                # under the table's heading and above what follows it (at most 30 mm each).
                if max(natural) <= width / count:
                    sizes = [width / count] * count
                elif sum(natural) < width:
                    sizes = [size * width / sum(natural) for size in natural]
                after = 0.0
                for later in blocks[index + 1:]:
                    if later[0] == 'break':
                        break
                    if later[0] == 'lines':
                        after += sum(5.6 * (1 + len(plain(runs)) // 95) for runs in later[1]) + 2.2
                    elif later[0] == 'item':
                        after += 6.4 * (1 + len(plain(later[3])) // 90)
                    else:
                        after += 10
                pdf.set_font(body, 'B', 10)
                header_lines = max(1 + int(pdf.get_string_width(clean(plain(md_runs(cell)))) // max(1.0, size - 4.5))
                                   for cell, size in zip(rows[0], sizes))
                pdf.set_font(body, '', 10)
                room = pdf.h - pdf.b_margin - pdf.get_y() - 5.4 * header_lines - 2.4 - after - 4
                share = room / max(1, len(rows) - 1)
                tall = min(30.0, share) if share > 7.8 else None
            with pdf.table(col_widths=sizes, width=sum(sizes), align='LEFT', text_align=tuple(aligns),
                           markdown=True, line_height=5.4, padding=(1.2, 2.2), repeat_headings=1,
                           headings_style=FontFace(emphasis='BOLD', fill_color=(236, 236, 236)),
                           borders_layout='ALL') as table:
                for number, row in enumerate(rows):
                    cells = table.row(min_height=tall if number and tall else None)
                    for cell in row:
                        cells.cell(clean(fpdf_markdown(md_runs(cell), base_bold=number == 0)))
            pdf.ln(3)
    return bytes(pdf.output())


def inline_signs(text: str) -> str:
    for sign, plain_sign in (('→', '->'), ('←', '<-'), ('⇒', '=>'), ('✓', 'v'), ('✔', 'v'), ('✗', 'x')):
        text = text.replace(sign, plain_sign)
    return text


def fit_columns(natural: list, width: float) -> list:
    """Column widths: each column as wide as its content when the table fits the page; otherwise the
    narrow columns keep their width and the wide ones share what is left (their cells wrap)."""
    if sum(natural) <= width:
        return natural
    sizes, free = [None] * len(natural), list(range(len(natural)))
    left = width
    while free:
        share = left / len(free)
        narrow = [i for i in free if natural[i] <= share]
        if not narrow:
            total = sum(natural[i] for i in free)
            for i in free:
                sizes[i] = left * natural[i] / total
            break
        for i in narrow:
            sizes[i] = natural[i]
            left -= natural[i]
            free.remove(i)
    return sizes


# Size and leading of each block in the plain PDF; the wrap width follows the size (Helvetica, A4, 50 pt margins).
PDF_STYLE = {'h1': ('F2', 22, 30), 'h2': ('F2', 16, 24), 'h3': ('F2', 13, 19)}
PDF_BODY = ('F1', 11, 15)


def pdf_plain(text: str) -> bytes:
    """A4 pages from the content without a PDF library: headings in Helvetica-Bold, bullets, tables as
    rows; a [pagebreak] line starts a new page (a presentation: one page per slide), a rule is a gap. WinAnsi encoding, so «—», «€»
    and curly quotes stay."""
    pages, page, y = [], [], 792
    for kind, value in md_blocks(text):
        if kind == 'break':
            if page:
                pages.append(page)
            page, y = [], 792
            continue
        font, size, leading = PDF_STYLE.get(kind, PDF_BODY)
        value = '   '.join(value) if kind == 'row' else value
        if kind in PDF_STYLE and page:
            y -= leading // 2
        for piece in wrap_points(value, size, font == 'F2') or ['']:
            if y < 50:
                pages.append(page)
                page, y = [], 792
            if piece:
                page.append((font, size, y, piece))
            y -= leading
    if page or not pages:
        pages.append(page)
    font_id = 3 + 2 * len(pages)
    kids = " ".join(f"{3 + 2 * index} 0 R" for index in range(len(pages)))
    objects = {
        1: b"<< /Type /Catalog /Pages 2 0 R >>",
        2: f"<< /Type /Pages /Kids [{kids}] /Count {len(pages)} >>".encode(),
        font_id: b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>",
        font_id + 1: b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica-Bold /Encoding /WinAnsiEncoding >>",
    }
    for index, lines in enumerate(pages):
        page_id = 3 + 2 * index
        stream_id = page_id + 1
        stream = page_stream(lines)
        objects[stream_id] = (
            f"<< /Length {len(stream)} >>\nstream\n".encode() + stream + b"\nendstream"
        )
        objects[page_id] = (
            f"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 595 842] "
            f"/Contents {stream_id} 0 R /Resources << /Font << /F1 {font_id} 0 R /F2 {font_id + 1} 0 R >> >> >>"
        ).encode()
    return assemble(objects)


def page_stream(lines: list) -> bytes:
    commands = []
    for font, size, y, text in lines:
        commands.append(f"BT /{font} {size} Tf 50 {y} Td ({pdf_escape(text)}) Tj ET")
    return "\n".join(commands).encode("cp1252", "replace")


def pdf_escape(text: str) -> str:
    encoded = text.encode("cp1252", "replace").decode("cp1252")
    return encoded.replace("\\", "\\\\").replace("(", "\\(").replace(")", "\\)")


def pdf_readable(payload: bytes, content: str) -> bool:
    """The PDF opens again: pages above zero and, when there was text, text read back from them. With the
    bundle's pypdf it is opened as a reader would; without it, its page tree and shown text are checked."""
    try:
        from pypdf import PdfReader
    except ImportError:
        PdfReader = None
    try:
        if PdfReader is not None:
            reader = PdfReader(io.BytesIO(payload))
            text = "".join(page.extract_text() or "" for page in reader.pages)
            return len(reader.pages) > 0 and (bool(text.strip()) or not content.strip())
        count = re.search(rb"/Type /Pages /Kids \[[^\]]*\] /Count (\d+)", payload)
        shown = re.search(rb"\((?:\\.|[^\\)])+\) Tj", payload)
        return bool(count) and int(count.group(1)) > 0 and payload.rstrip().endswith(b"%%EOF") \
            and (bool(shown) or not content.strip())
    except Exception:
        return False


def text_points(text: str, size: int, bold: bool) -> float:
    """About how wide `text` is in Helvetica at `size` points (capitals and m/w wide, i/l/punctuation narrow)."""
    def em(c):
        if c in "il.,;:!|'`()[] ":
            return 0.28
        if c in 'WM@m':
            return 0.95 if c in 'W@' else 0.84
        if c == 'w':
            return 0.73
        if c.isupper() or c in '—%&':
            return 0.72
        return 0.56
    return sum(em(c) for c in text) * size * (1.07 if bold else 1.0)


def wrap_points(text: str, size: int, bold: bool, width: float = 495) -> list[str]:
    """`text` cut into lines that fit `width` points of an A4 page between 50 pt margins."""
    if text == "":
        return [""]
    lines, current = [], ""
    for word in text.split(" "):
        while text_points(word, size, bold) > width:
            cut = len(word)
            while cut > 1 and text_points(word[:cut], size, bold) > width:
                cut -= 1
            if current:
                lines.append(current)
                current = ""
            lines.append(word[:cut])
            word = word[cut:]
        candidate = word if current == "" else f"{current} {word}"
        if text_points(candidate, size, bold) <= width:
            current = candidate
        else:
            lines.append(current)
            current = word
    if current or not lines:
        lines.append(current)
    return lines


def assemble(objects: dict[int, bytes]) -> bytes:
    chunks = [b"%PDF-1.4\n"]
    offsets = {}
    for number in sorted(objects):
        offsets[number] = sum(len(chunk) for chunk in chunks)
        chunks.append(f"{number} 0 obj\n".encode())
        chunks.append(objects[number])
        chunks.append(b"\nendobj\n")
    startxref = sum(len(chunk) for chunk in chunks)
    size = max(objects) + 1
    xref = [f"xref\n0 {size}\n", "0000000000 65535 f \n"]
    for number in range(1, size):
        xref.append(f"{offsets.get(number, 0):010d} 00000 n \n")
    chunks.append("".join(xref).encode())
    chunks.append(
        f"trailer\n<< /Size {size} /Root 1 0 R >>\nstartxref\n{startxref}\n%%EOF\n".encode()
    )
    return b"".join(chunks)


DOCX_NS = ('xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" '
           'xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"')
DOCX_HEADING = {1: 32, 2: 26, 3: 23, 4: 22, 5: 22, 6: 22}
DOCX_STYLES = (
    '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>'
    f'<w:styles {DOCX_NS}>'
    '<w:docDefaults><w:rPrDefault><w:rPr><w:rFonts w:ascii="Arial" w:hAnsi="Arial" w:eastAsia="Arial" w:cs="Arial"/>'
    '<w:sz w:val="22"/><w:szCs w:val="22"/><w:lang w:val="en-GB"/></w:rPr></w:rPrDefault>'
    '<w:pPrDefault><w:pPr><w:spacing w:after="120" w:line="264" w:lineRule="auto"/></w:pPr></w:pPrDefault></w:docDefaults>'
    '<w:style w:type="paragraph" w:default="1" w:styleId="Normal"><w:name w:val="Normal"/><w:qFormat/>'
    '<w:rPr><w:rFonts w:ascii="Arial" w:hAnsi="Arial" w:cs="Arial"/></w:rPr></w:style>'
    + ''.join(
        f'<w:style w:type="paragraph" w:styleId="Heading{level}"><w:name w:val="heading {level}"/>'
        '<w:basedOn w:val="Normal"/><w:next w:val="Normal"/><w:uiPriority w:val="9"/><w:qFormat/>'
        f'<w:pPr><w:keepNext/><w:keepLines/><w:spacing w:before="{280 if level == 1 else 200}" w:after="80"/>'
        f'<w:outlineLvl w:val="{level - 1}"/></w:pPr><w:rPr><w:b/><w:bCs/><w:sz w:val="{size}"/><w:szCs w:val="{size}"/></w:rPr></w:style>'
        for level, size in DOCX_HEADING.items())
    + '<w:style w:type="paragraph" w:styleId="ListParagraph"><w:name w:val="List Paragraph"/><w:basedOn w:val="Normal"/>'
    '<w:uiPriority w:val="34"/><w:qFormat/><w:pPr><w:spacing w:after="40"/><w:ind w:left="720"/><w:contextualSpacing/></w:pPr></w:style>'
    '<w:style w:type="paragraph" w:customStyle="1" w:styleId="Code"><w:name w:val="Code"/><w:basedOn w:val="Normal"/>'
    '<w:pPr><w:shd w:val="clear" w:color="auto" w:fill="F2F2F2"/><w:spacing w:after="0" w:line="240" w:lineRule="auto"/></w:pPr>'
    '<w:rPr><w:rFonts w:ascii="Courier New" w:hAnsi="Courier New" w:cs="Courier New"/><w:sz w:val="19"/></w:rPr></w:style>'
    '<w:style w:type="paragraph" w:styleId="Footer"><w:name w:val="footer"/><w:basedOn w:val="Normal"/>'
    '<w:pPr><w:jc w:val="center"/></w:pPr><w:rPr><w:sz w:val="16"/></w:rPr></w:style>'
    '<w:style w:type="character" w:styleId="Hyperlink"><w:name w:val="Hyperlink"/><w:rPr><w:color w:val="0563C1"/>'
    '<w:u w:val="single"/></w:rPr></w:style>'
    '<w:style w:type="table" w:default="1" w:styleId="TableNormal"><w:name w:val="Normal Table"/><w:tblPr><w:tblInd w:w="0" w:type="dxa"/>'
    '<w:tblCellMar><w:top w:w="0" w:type="dxa"/><w:left w:w="108" w:type="dxa"/><w:bottom w:w="0" w:type="dxa"/>'
    '<w:right w:w="108" w:type="dxa"/></w:tblCellMar></w:tblPr></w:style>'
    '<w:style w:type="table" w:styleId="TableGrid"><w:name w:val="Table Grid"/><w:basedOn w:val="TableNormal"/>'
    '<w:pPr><w:spacing w:after="0" w:line="240" w:lineRule="auto"/></w:pPr><w:tblPr><w:tblBorders>'
    + ''.join(f'<w:{side} w:val="single" w:sz="4" w:space="0" w:color="808080"/>' for side in ('top', 'left', 'bottom', 'right', 'insideH', 'insideV'))
    + '</w:tblBorders><w:tblCellMar><w:top w:w="40" w:type="dxa"/><w:bottom w:w="40" w:type="dxa"/></w:tblCellMar></w:tblPr></w:style>'
    '</w:styles>')
# A list's two levels: its own shape, then the shape of its first nested item (a bullet under a numbered
# step stays a bullet).
DOCX_LEVEL = {('bullet', 0): ('bullet', '\u2022'), ('bullet', 1): ('bullet', '\u2013'),
              ('decimal', 0): ('decimal', '%1.'), ('decimal', 1): ('decimal', '%2.')}


def docx_runs(runs: list, rels: list, base_bold=False, title=False) -> str:
    """Word runs for Markdown runs: bold, italic, code in Courier New, links as real hyperlinks."""
    out = []
    for text, bold, italic, code, link in runs:
        props = ''.join(('<w:rStyle w:val="Hyperlink"/>' if link else '',
                         '<w:rFonts w:ascii="Courier New" w:hAnsi="Courier New" w:cs="Courier New"/>' if code else '',
                         '<w:b/>' if bold and not base_bold else '', '<w:i/>' if italic else '',
                         '<w:sz w:val="46"/><w:szCs w:val="46"/>' if title else ''))
        run = f'<w:r>{"<w:rPr>" + props + "</w:rPr>" if props else ""}<w:t xml:space="preserve">{xml_escape(text)}</w:t></w:r>'
        if link:
            rels.append(link)
            run = f'<w:hyperlink r:id="rIdLink{len(rels)}" w:history="1">{run}</w:hyperlink>'
        out.append(run)
    return ''.join(out)


def docx_bytes(text: str, title: str = "") -> bytes:
    """A Word document from the Markdown: headings in Word's Heading styles, bold, italic and code runs,
    links, bullet and numbered lists as Word lists (one level nested), tables as Word tables (bold
    repeated header row, numbers right-aligned), code blocks, rules, page numbers in the footer; a
    [pagebreak] line is a page break."""
    body, rels, lists, current = [], [], [], None
    blocks = md_document(text)
    if title and (not blocks or blocks[0][0] != 'heading'):
        blocks.insert(0, ('heading', 1, [(title, False, False, False, None)]))
    for block in blocks or [('lines', [[]])]:
        kind = block[0]
        if kind != 'item':
            current = None
        if kind == 'break':
            body.append('<w:p><w:r><w:br w:type="page"/></w:r></w:p>')
        elif kind == 'heading':
            level = min(block[1], 6)
            title_block = ''
            if not body:
                title = plain(block[2])
                title_block = ('<w:pBdr><w:bottom w:val="single" w:sz="10" w:space="7" w:color="526B7A"/></w:pBdr>'
                               '<w:spacing w:before="0" w:after="320"/>')
            body.append(f'<w:p><w:pPr><w:pStyle w:val="Heading{level}"/>{title_block}</w:pPr>'
                        f'{docx_runs(block[2], rels, base_bold=True, title=bool(title_block))}</w:p>')
        elif kind == 'lines':
            lines = [docx_runs(runs, rels) for runs in block[1]]
            body.append(f'<w:p>{"<w:r><w:br/></w:r>".join(lines)}</w:p>')
        elif kind == 'item':
            _, level, label, runs = block
            shape = 'decimal' if label else 'bullet'
            if level == 0 and (current is None or current[0] != shape):
                start = int(re.match(r'\d+', label).group()) if label else 1
                lists.append([shape, start, None])
                current = (shape, len(lists))
            elif current is None:
                lists.append([shape, 1, None])
                current = (shape, len(lists))
            if level == 1 and lists[current[1] - 1][2] is None:
                lists[current[1] - 1][2] = shape
            body.append(f'<w:p><w:pPr><w:pStyle w:val="ListParagraph"/><w:numPr><w:ilvl w:val="{level}"/>'
                        f'<w:numId w:val="{current[1]}"/></w:numPr></w:pPr>{docx_runs(runs, rels)}</w:p>')
        elif kind == 'code':
            lines = [f'<w:t xml:space="preserve">{xml_escape(line)}</w:t>' for line in block[1].split('\n')]
            body.append(f'<w:p><w:pPr><w:pStyle w:val="Code"/></w:pPr><w:r>{"<w:br/>".join(lines)}</w:r></w:p>')
            body.append('<w:p/>')
        elif kind == 'rule':
            body.append('<w:p><w:pPr><w:pBdr><w:bottom w:val="single" w:sz="6" w:space="1" w:color="A0A0A0"/></w:pBdr></w:pPr></w:p>')
        elif kind == 'table':
            rows, aligns = block[1], column_aligns(block[1], block[2])
            count = len(aligns)
            weights = [max(5, min(44, max((len(plain(md_runs(row[c]))) for row in rows if c < len(row)), default=0)))
                       for c in range(count)]
            total_weight = sum(weights)
            widths = [int(9638 * weight / total_weight) for weight in weights]
            widths[-1] += 9638 - sum(widths)
            grid = ''.join(f'<w:gridCol w:w="{width}"/>' for width in widths)
            # Borders on the table itself too: macOS Quick Look ignores a table style's borders.
            borders = ''.join(f'<w:{side} w:val="single" w:sz="4" w:space="0" w:color="808080"/>'
                              for side in ('top', 'left', 'bottom', 'right', 'insideH', 'insideV'))
            out = [f'<w:tbl><w:tblPr><w:tblStyle w:val="TableGrid"/><w:tblW w:w="9638" w:type="dxa"/><w:tblBorders>{borders}</w:tblBorders>'
                   f'<w:tblLook w:val="04A0" w:firstRow="1" w:lastRow="0" w:firstColumn="0" w:lastColumn="0" w:noHBand="0" w:noVBand="1"/>'
                   f'</w:tblPr><w:tblGrid>{grid}</w:tblGrid>']
            for number, row in enumerate(rows):
                header = number == 0
                cells = []
                for column in range(count):
                    runs = md_runs(row[column]) if column < len(row) else []
                    if header:
                        runs = [(t, True, i, c, l) for t, _b, i, c, l in runs]
                    align = {'R': 'right', 'C': 'center'}.get(aligns[column], 'left')
                    shade = '<w:shd w:val="clear" w:color="auto" w:fill="E0E9ED"/>' if header else ''
                    cells.append(f'<w:tc><w:tcPr><w:tcW w:w="{widths[column]}" w:type="dxa"/>{shade}</w:tcPr><w:p><w:pPr><w:jc w:val="{align}"/></w:pPr>'
                                 f'{docx_runs(runs, rels)}</w:p></w:tc>')
                props = '<w:trPr><w:tblHeader/></w:trPr>' if header else ''
                out.append(f'<w:tr>{props}{"".join(cells)}</w:tr>')
            out.append('</w:tbl>')
            body.append(''.join(out))
            body.append('<w:p/>')
    footer_field = ('<w:r><w:fldChar w:fldCharType="begin"/></w:r><w:r><w:instrText xml:space="preserve"> PAGE </w:instrText></w:r>'
                    '<w:r><w:fldChar w:fldCharType="separate"/></w:r><w:r><w:t>1</w:t></w:r><w:r><w:fldChar w:fldCharType="end"/></w:r>')
    footer = (f'<?xml version="1.0" encoding="UTF-8" standalone="yes"?><w:ftr {DOCX_NS}>'
              f'<w:p><w:pPr><w:pStyle w:val="Footer"/></w:pPr>{footer_field}</w:p></w:ftr>')
    document = (
        '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>'
        f'<w:document {DOCX_NS}><w:body>{"".join(body)}'
        '<w:sectPr><w:footerReference w:type="default" r:id="rIdFooter"/><w:pgSz w:w="11906" w:h="16838"/>'
        '<w:pgMar w:top="1134" w:right="1134" w:bottom="1134" w:left="1134" w:header="567" w:footer="567" w:gutter="0"/>'
        '</w:sectPr></w:body></w:document>')
    abstract, nums = [], []
    for number, (shape, start, nested) in enumerate(lists, start=1):
        levels = []
        for level, kind in enumerate((shape, nested or shape)):
            fmt, sign = DOCX_LEVEL[(kind, level)]
            first = start if level == 0 else 1
            levels.append(f'<w:lvl w:ilvl="{level}"><w:start w:val="{first}"/><w:numFmt w:val="{fmt}"/>'
                          f'<w:lvlText w:val="{xml_escape(sign)}"/><w:lvlJc w:val="left"/>'
                          f'<w:pPr><w:ind w:left="{720 + 360 * level}" w:hanging="360"/></w:pPr></w:lvl>')
        abstract.append(f'<w:abstractNum w:abstractNumId="{number}"><w:multiLevelType w:val="hybridMultilevel"/>{"".join(levels)}</w:abstractNum>')
        nums.append(f'<w:num w:numId="{number}"><w:abstractNumId w:val="{number}"/></w:num>')
    numbering = (f'<?xml version="1.0" encoding="UTF-8" standalone="yes"?><w:numbering {DOCX_NS}>'
                 f'{"".join(abstract)}{"".join(nums)}</w:numbering>')
    links = ''.join(f'<Relationship Id="rIdLink{i}" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/hyperlink" '
                    f'Target="{xml_escape(url, {chr(34): "&quot;"})}" TargetMode="External"/>' for i, url in enumerate(rels, start=1))
    document_rels = (
        '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>'
        '<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">'
        '<Relationship Id="rIdStyles" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles" Target="styles.xml"/>'
        '<Relationship Id="rIdNumbering" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/numbering" Target="numbering.xml"/>'
        '<Relationship Id="rIdFooter" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/footer" Target="footer1.xml"/>'
        f'{links}</Relationships>')
    content_types = """<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
<Default Extension="xml" ContentType="application/xml"/>
<Override PartName="/docProps/core.xml" ContentType="application/vnd.openxmlformats-package.core-properties+xml"/>
<Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/>
<Override PartName="/word/styles.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml"/>
<Override PartName="/word/numbering.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.numbering+xml"/>
<Override PartName="/word/footer1.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.footer+xml"/>
</Types>"""
    rels_root = """<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/>
<Relationship Id="rIdCore" Type="http://schemas.openxmlformats.org/package/2006/relationships/metadata/core-properties" Target="docProps/core.xml"/>
</Relationships>"""
    return zip_bytes({
        "[Content_Types].xml": content_types,
        "_rels/.rels": rels_root,
        "word/document.xml": document,
        "docProps/core.xml": ('<cp:coreProperties xmlns:cp="http://schemas.openxmlformats.org/package/2006/metadata/core-properties" '
                              'xmlns:dc="http://purl.org/dc/elements/1.1/">'
                              f'<dc:title>{xml_escape(title)}</dc:title><dc:creator/></cp:coreProperties>'),
        "word/_rels/document.xml.rels": document_rels,
        "word/styles.xml": DOCX_STYLES,
        "word/numbering.xml": numbering,
        "word/footer1.xml": footer,
    })


# Excel (live 2026-11-30, item 4: every cell was text, the totals typed values, the sheet «Foglio» in an
# English chat). Cells are typed: numbers, percentages, amounts and dates as numbers with a format, a
# cell starting with = as a formula (with its computed value, for viewers that do not compute), a typed
# total row or column that is exactly the sum of the cells before it as =SUM(...). Header row bold and
# frozen, columns as wide as their content; each Markdown table under its own heading is a sheet.
XLSX_CURRENCY = {'€': '€', 'eur': '€', '$': '$', 'usd': '$', '£': '£', 'gbp': '£', 'chf': 'CHF'}
XLSX_AMOUNT = re.compile(r'(?P<neg>-|\()?\s*(?P<pre>€|\$|£|EUR|USD|GBP|CHF)?\s*(?P<sign>[-+])?(?P<num>\d[\d.,\' \u00a0]*)'
                         r'\s*(?P<post>%|€|\$|£|EUR|USD|GBP|CHF)?\s*\)?', re.I)
XLSX_DATE = re.compile(r'(\d{4})-(\d{1,2})-(\d{1,2})|(\d{1,2})[/.](\d{1,2})[/.](\d{4})')
TOTAL_WORDS = re.compile(r'\b(tot|total[ei]?|totals|subtotal|sum|somma|gesamt)\b', re.I)
XLSX_FORMATS = {'int': 0, 'thousands': 3, 'decimal2': 4, 'percent': 9, 'percent2': 10}


def xlsx_number(text: str):
    """(value, format) when `text` is a number, an amount, a percentage or a date; None otherwise.
    A digit string with leading zeros (a code, a postcode) stays text."""
    import datetime
    text = text.strip()
    date = XLSX_DATE.fullmatch(text)
    if date:
        if date.group(1):
            year, month, day, shape = int(date.group(1)), int(date.group(2)), int(date.group(3)), 'yyyy-mm-dd'
        else:
            first, second, year = int(date.group(4)), int(date.group(5)), int(date.group(6))
            month_first = second > 12 or (first <= 12 and earendel_english() and '/' in text)
            day, month = (second, first) if month_first else (first, second)
            shape = 'mm/dd/yyyy' if month_first else 'dd/mm/yyyy'
        try:
            return (datetime.date(year, month, day) - datetime.date(1899, 12, 30)).days, shape
        except ValueError:
            return None
    amount = XLSX_AMOUNT.fullmatch(text)
    if not amount or (amount.group('pre') and amount.group('post') and amount.group('post') != '%'):
        return None
    digits = amount.group('num').strip()
    if re.fullmatch(r'0\d+', digits) or sum(c.isdigit() for c in digits) > 15:
        return None  # a code, or more digits than a spreadsheet number keeps (an order or card number)
    grouped = r'\d{1,3}(?:[.,\' \u00a0]\d{3})+'
    if re.fullmatch(grouped + r'(?:[.,]\d+)?', digits) and len(re.findall(r'[.,\' \u00a0]', digits)) > 1:
        tail = re.search(r'([.,])\d{1,2}$', digits)
        decimal = tail.group(1) if tail else None
    elif re.fullmatch(r'[1-9]\d{0,2}[.,\' \u00a0]\d{3}', digits):
        decimal = None  # «1.500» or «1,500»: thousands; «0.032» is a fraction (live c9f784142: a rate became 32)
    elif re.fullmatch(r'\d+(?:[.,]\d+)?', digits):
        decimal = re.search(r'[.,]', digits).group() if re.search(r'[.,]', digits) else None
    else:
        return None
    whole, _, fraction = digits.rpartition(decimal) if decimal else (digits, '', '')
    whole = re.sub(r'[.,\' \u00a0]', '', whole if decimal else digits)
    value = float(f'{whole}.{fraction}') if decimal else int(whole)
    if amount.group('neg') or amount.group('sign') == '-':
        value = -value
    places = len(fraction)
    if amount.group('post') == '%':
        return value / 100, 'percent2' if places else 'percent'
    sign = XLSX_CURRENCY.get((amount.group('pre') or amount.group('post') or '').lower())
    if sign:
        return value, (f'"{sign}" #,##0.00' if amount.group('pre') else f'#,##0.00 "{sign}"')
    if places == 2:
        return value, 'decimal2'
    if decimal is None and re.search(r'[.,\' \u00a0]', digits):
        return value, 'thousands'
    return value, 'int'


def xlsx_formula(text: str) -> str:
    """A formula as Excel stores it: no «=», English function names and «,» between arguments."""
    body = text.strip()[1:].strip()
    for local, name in (('SOMMA', 'SUM'), ('MEDIA', 'AVERAGE'), ('ARROTONDA', 'ROUND'), ('SE', 'IF')):
        body = re.sub(rf'\b{local}\s*\(', f'{name}(', body, flags=re.I)
    return re.sub(r';(?=(?:[^"]*"[^"]*")*[^"]*$)', ',', body)


def xlsx_reference(name: str):
    match = re.fullmatch(r'\$?([A-Z]{1,3})\$?(\d+)', name)
    if not match:
        return None
    column = 0
    for letter in match.group(1):
        column = column * 26 + ord(letter) - 64
    return int(match.group(2)) - 1, column - 1


def xlsx_evaluate(formula: str, value_of):
    """The value of a formula made of numbers, cell references, + - * / ( ) and SUM(...); None for
    anything else (Excel computes it on opening: fullCalcOnLoad)."""
    tokens = re.findall(r'\$?[A-Z]{1,3}\$?\d+:\$?[A-Z]{1,3}\$?\d+|\$?[A-Z]{1,3}\$?\d+|SUM|\d+(?:\.\d+)?|[-+*/(),]|\S', formula.upper())
    at = [0]

    def peek():
        return tokens[at[0]] if at[0] < len(tokens) else None

    def take():
        at[0] += 1
        return tokens[at[0] - 1]

    def cells(token):
        if ':' in token:
            (r1, c1), (r2, c2) = (xlsx_reference(part) for part in token.split(':'))
            return [value_of(r, c) for r in range(min(r1, r2), max(r1, r2) + 1) for c in range(min(c1, c2), max(c1, c2) + 1)]
        return [value_of(*xlsx_reference(token))]

    def atom():
        token = take()
        if token == '(':
            value = expr()
            if take() != ')':
                raise ValueError
            return value
        if token == '-':
            return -atom()
        if token == '+':
            return atom()
        if token == 'SUM':
            if take() != '(':
                raise ValueError
            total = 0
            while True:
                part = peek()
                if part and re.fullmatch(r'\$?[A-Z]{1,3}\$?\d+(:\$?[A-Z]{1,3}\$?\d+)?', part):
                    take()
                    total += sum(v for v in cells(part) if isinstance(v, (int, float)))
                else:
                    total += expr()
                separator = take()
                if separator == ')':
                    return total
                if separator != ',':
                    raise ValueError
        if re.fullmatch(r'\d+(?:\.\d+)?', token):
            return float(token)
        if xlsx_reference(token):
            value = cells(token)[0]
            if value is None:
                return 0
            if not isinstance(value, (int, float)):
                raise ValueError
            return value
        raise ValueError

    def term():
        value = atom()
        while peek() in ('*', '/'):
            value = value * atom() if take() == '*' else value / atom()
        return value

    def expr():
        value = term()
        while peek() in ('+', '-'):
            value = value + term() if take() == '+' else value - term()
        return value

    try:
        value = expr()
        return None if at[0] != len(tokens) else round(value, 10)
    except (ValueError, ZeroDivisionError, TypeError, IndexError, RecursionError):
        return None


def xlsx_cells(rows: list) -> list:
    """Each cell as {'text', 'value', 'format', 'formula', 'bold'}; typed totals become sums."""
    grid = []
    for row in rows:
        out = []
        for raw in row:
            runs = md_runs(raw)
            text = plain(runs).strip()
            bold = bool(runs) and all(run[1] for run in runs if run[0].strip())
            cell = {'text': text, 'value': None, 'format': None, 'formula': None, 'bold': bold}
            if len(text) > 1 and text.startswith('='):
                cell['formula'] = xlsx_formula(text)
            else:
                number = xlsx_number(text) if text else None
                if number:
                    cell['value'], cell['format'] = number
            out.append(cell)
        grid.append(out)
    width = max((len(row) for row in grid), default=0)
    for row in grid:
        row.extend({'text': '', 'value': None, 'format': None, 'formula': None, 'bold': False} for _ in range(width - len(row)))

    def number(r, c):
        return grid[r][c]['value'] if grid[r][c]['formula'] is None else None

    def same(a, b):
        return a is not None and b is not None and abs(a - b) <= 1e-9 * max(1.0, abs(a), abs(b))

    # A total column: on every data row, the sum of the numbers from the row's first number up to it.
    data = range(1, len(grid))
    for c in range(width):
        spans = []
        for r in data:
            if number(r, c) is None:
                continue
            first = next((k for k in range(c) if number(r, k) is not None), None)
            if first is None or c - first < 2 or any(number(r, k) is None for k in range(first, c)):
                spans = None
                break
            if not same(sum(number(r, k) for k in range(first, c)), number(r, c)):
                spans = None
                break
            spans.append((r, first))
        if spans and len(spans) >= 2:
            for r, first in spans:
                grid[r][c]['formula'] = f'SUM({column_name(first)}{r + 1}:{column_name(c - 1)}{r + 1})'
    # A total row: the last row, named a total (or all bold), each of its numbers the sum of the
    # numbers above it in its column.
    last = len(grid) - 1
    if last >= 3:
        columns = [c for c in range(width) if grid[last][c]['value'] is not None]
        sums = {}
        for c in columns:
            above = [grid[r][c]['value'] for r in range(1, last) if grid[r][c]['value'] is not None]
            sums[c] = sum(above) if len(above) >= 2 else None
        label = ' '.join(cell['text'] for cell in grid[last] if cell['value'] is None)
        named = all(cell['bold'] for cell in grid[last] if cell['text']) or TOTAL_WORDS.search(label)
        if columns and named and all(same(sums[c], grid[last][c]['value']) for c in columns):
            for c in columns:
                grid[last][c]['formula'] = f'SUM({column_name(c)}2:{column_name(c)}{last})'
                grid[last][c]['format'] = grid[last][c]['format'] or next(
                    (grid[r][c]['format'] for r in range(1, last) if grid[r][c]['format']), None)
    # Computed values of the formulas, a formula's own references first.
    done, busy = {}, set()

    def value_of(r, c):
        if r >= len(grid) or c >= width or r < 0 or c < 0:
            return None
        cell = grid[r][c]
        if cell['formula'] is None:
            return cell['value'] if cell['value'] is not None else (cell['text'] or None)
        if (r, c) in busy:
            raise ValueError
        if (r, c) not in done:
            busy.add((r, c))
            done[(r, c)] = xlsx_evaluate(cell['formula'], value_of)
            busy.discard((r, c))
        return done[(r, c)]

    for r, row in enumerate(grid):
        for c, cell in enumerate(row):
            if cell['formula'] is not None:
                try:
                    cell['value'] = value_of(r, c)
                except ValueError:
                    cell['value'] = None
                if cell['format'] is None:
                    referenced = [xlsx_reference(ref) for ref in re.findall(r'\$?[A-Z]{1,3}\$?\d+', cell['formula'])]
                    formats = {grid[k][j]['format'] for k, j in filter(None, referenced)
                               if k < len(grid) and j < width and grid[k][j]['format'] not in (None, 'int')}
                    cell['format'] = formats.pop() if len(formats) == 1 else None
    return grid


def sheet_name(text: str, taken: set) -> str:
    """A valid, unique Excel sheet name (31 characters, no []:*?/\\) cut at a word."""
    name = re.sub(r'[\[\]:*?/\\]', ' ', text).split(' (')[0]
    name = re.sub(r'\s+', ' ', name).strip(" '")
    if len(name) > 31:
        name = (name[:32].rsplit(' ', 1)[0].rstrip(' —–-,;') or name)[:31]
    base, number = name or 'Sheet', 2
    while name.casefold() in taken:
        suffix = f' ({number})'
        name, number = base[:31 - len(suffix)] + suffix, number + 1
    taken.add(name.casefold())
    return name


def xlsx_sheets(text: str) -> list:
    """[(name or None, rows, notes)]: one per Markdown table, named by the heading above it; the
    section's other lines are kept under the table. Content with no Markdown table is CSV rows."""
    sheets, heading, notes = [], None, []
    for block in md_document(text):
        if block[0] == 'heading':
            heading = plain(block[2]).strip() or heading
        elif block[0] == 'table':
            sheets.append([heading, block[1], []])
            heading = None
        elif block[0] == 'lines' and sheets:
            sheets[-1][2].extend(plain(runs) for runs in block[1])
    if sheets:
        return sheets
    rows = list(csv.reader(io.StringIO(text if text.strip() else ''))) or [['']]
    return [[None, rows, []]]


def xlsx_bytes(text: str, title: str = "") -> bytes:
    styles = {(False, 0, 0): 0}
    custom = {}

    def style(bold, shape, fill):
        number = XLSX_FORMATS.get(shape, 0) if shape in XLSX_FORMATS or shape is None else None
        if number is None:
            number = custom.setdefault(shape, 164 + len(custom))
        return styles.setdefault((bold, number, fill), len(styles))

    taken, sheets = set(), []
    default = 'Sheet' if earendel_english() else 'Foglio'
    for index, (heading, rows, notes) in enumerate(xlsx_sheets(text), start=1):
        grid = xlsx_cells(rows)
        # Prefer the workbook title, then a descriptive column header for anonymous workbooks.
        header = rows[0][0] if rows and rows[0] else ''
        label = next((s for s in (title, header) if re.search(r'[^\W\d_]{2}', s)), '')
        name = sheet_name(heading or label or f'{default}{index}', taken)
        sheet_rows, widths = [], {}
        header_formats = {}
        for c, cell in enumerate(grid[0]):
            label = cell['text']
            unit = re.search(r'€|\$|£|\b(?:EUR|USD|GBP|CHF)\b', label, re.I)
            if unit:
                header_formats[c] = f'#,##0.00 "{XLSX_CURRENCY[unit[0].lower()]}"'
            elif '%' in label or re.search(r'\b(?:percent(?:age)?|percentuale)\b', label, re.I):
                # Preserve the source numbers that formulas reference. Raw points (25, 1) and
                # fractional rates (0.25, 0.01) each get a consistent display across the column.
                points = any(row[c]['format'] in ('int', 'decimal2', 'thousands')
                             and isinstance(row[c]['value'], (float, int)) and abs(row[c]['value']) > 1
                             for row in grid[1:] if row[c]['formula'] is None)
                header_formats[c] = '0.00"%"' if points else 'percent2'
            elif re.fullmatch(r'date|data', label.strip(), re.I):
                header_formats[c] = 'yyyy-mm-dd'
        for r, row in enumerate(grid):
            row_label = row[0]['text'].strip(' :') if row else ''
            total = TOTAL_WORDS.fullmatch(row_label) or row_label.casefold() in ('grand total', 'totale generale')
            fill = 2 if r == 0 else 3 if total else 0
            cells = []
            for c, cell in enumerate(row):
                ref = f'{column_name(c)}{r + 1}'
                bold = cell['bold'] or bool(fill)
                if not cell['text']:
                    if fill:
                        cells.append(f'<c r="{ref}" s="{style(True, None, fill)}"/>')
                    continue
                shape = cell['format']
                if r and c in header_formats and shape in (None, 'int', 'thousands', 'decimal2'):
                    shape = header_formats[c]
                s = style(bold, shape if r else None, fill)
                shown = cell['text']
                if cell['formula'] is not None:
                    value = '' if cell['value'] is None or isinstance(cell['value'], str) else f'<v>{format(cell["value"], ".15g")}</v>'
                    cells.append(f'<c r="{ref}" s="{s}"><f>{xml_escape(cell["formula"])}</f>{value}</c>')
                    shown = format(cell['value'], ',.2f') if isinstance(cell['value'], (int, float)) else shown
                elif cell['value'] is not None and r > 0:
                    cells.append(f'<c r="{ref}" s="{s}"><v>{format(cell["value"], ".15g")}</v></c>')
                else:
                    cells.append(f'<c r="{ref}" s="{s}" t="inlineStr"><is><t>{xml_escape(cell["text"])}</t></is></c>')
                widths[c] = max(widths.get(c, 0), len(shown) * (1.1 if bold else 1.0))
            sheet_rows.append(f'<row r="{r + 1}">{"".join(cells)}</row>')
        for offset, note in enumerate(notes, start=len(grid) + 2):
            sheet_rows.append(f'<row r="{offset}"><c r="A{offset}" t="inlineStr"><is><t>'
                              f'{xml_escape(note)}</t></is></c></row>')
        last_row = len(grid) + (len(notes) + 1 if notes else 0)
        cols = ''.join(f'<col min="{c + 1}" max="{c + 1}" width="{min(max(w + 2.5, 8), 60):.1f}" customWidth="1"/>'
                       for c, w in sorted(widths.items()))
        frozen = ('<sheetViews><sheetView workbookViewId="0"><pane ySplit="1" topLeftCell="A2" activePane="bottomLeft" '
                  'state="frozen"/><selection pane="bottomLeft" activeCell="A2" sqref="A2"/></sheetView></sheetViews>'
                  if len(grid) > 1 else '<sheetViews><sheetView workbookViewId="0"/></sheetViews>')
        sheets.append((name, (
            '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>'
            '<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">'
            '<sheetPr><pageSetUpPr fitToPage="1"/></sheetPr>'
            f'<dimension ref="A1:{column_name(max(len(grid[0]), 1) - 1)}{max(last_row, 1)}"/>{frozen}'
            f'<sheetFormatPr defaultRowHeight="15"/>{"<cols>" + cols + "</cols>" if cols else ""}'
            f"<sheetData>{''.join(sheet_rows)}</sheetData>"
            '<pageSetup fitToWidth="1" fitToHeight="0"/></worksheet>')))
    overrides = ''.join(f'<Override PartName="/xl/worksheets/sheet{i}.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/>'
                        for i in range(1, len(sheets) + 1))
    content_types = ('<?xml version="1.0" encoding="UTF-8" standalone="yes"?>'
                     '<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">'
                     '<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>'
                     '<Default Extension="xml" ContentType="application/xml"/>'
                     '<Override PartName="/xl/workbook.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/>'
                     f'{overrides}'
                     '<Override PartName="/xl/styles.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.styles+xml"/>'
                     '</Types>')
    root_rels = """<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="xl/workbook.xml"/>
</Relationships>"""
    listed = ''.join(f'<sheet name="{xml_escape(name, {chr(34): "&quot;"})}" sheetId="{i}" r:id="rId{i}"/>'
                     for i, (name, _xml) in enumerate(sheets, start=1))
    workbook = ('<?xml version="1.0" encoding="UTF-8" standalone="yes"?>'
                '<workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" '
                'xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">'
                f'<sheets>{listed}</sheets><calcPr calcId="191029" fullCalcOnLoad="1"/></workbook>')
    links = ''.join(f'<Relationship Id="rId{i}" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet{i}.xml"/>'
                    for i in range(1, len(sheets) + 1))
    workbook_rels = ('<?xml version="1.0" encoding="UTF-8" standalone="yes"?>'
                     '<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">'
                     f'{links}<Relationship Id="rId{len(sheets) + 1}" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles" Target="styles.xml"/>'
                     '</Relationships>')
    formats = ''.join(f'<numFmt numFmtId="{number}" formatCode="{xml_escape(code, {chr(34): "&quot;"})}"/>'
                      for code, number in custom.items())
    xfs = ''.join(f'<xf numFmtId="{number}" fontId="{1 if bold else 0}" fillId="{fill}" applyFill="{int(bool(fill))}" borderId="0" xfId="0"'
                  f'{" applyNumberFormat=" + chr(34) + "1" + chr(34) if number else ""}{" applyFont=" + chr(34) + "1" + chr(34) if bold else ""}/>'
                  for (bold, number, fill), _index in sorted(styles.items(), key=lambda item: item[1]))
    stylesheet = ('<?xml version="1.0" encoding="UTF-8" standalone="yes"?>'
                  '<styleSheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">'
                  f'{"<numFmts count=" + chr(34) + str(len(custom)) + chr(34) + ">" + formats + "</numFmts>" if custom else ""}'
                  '<fonts count="2"><font><sz val="11"/><name val="Calibri"/></font><font><b/><sz val="11"/><name val="Calibri"/></font></fonts>'
                  '<fills count="4"><fill><patternFill patternType="none"/></fill><fill><patternFill patternType="gray125"/></fill>'
                  '<fill><patternFill patternType="solid"><fgColor rgb="FFCDDFE7"/></patternFill></fill>'
                  '<fill><patternFill patternType="solid"><fgColor rgb="FFE4ECEF"/></patternFill></fill></fills>'
                  '<borders count="1"><border><left/><right/><top/><bottom/><diagonal/></border></borders>'
                  '<cellStyleXfs count="1"><xf numFmtId="0" fontId="0" fillId="0" borderId="0"/></cellStyleXfs>'
                  f'<cellXfs count="{len(styles)}">{xfs}</cellXfs>'
                  '<cellStyles count="1"><cellStyle name="Normal" xfId="0" builtinId="0"/></cellStyles>'
                  '</styleSheet>')
    parts = {'[Content_Types].xml': content_types, '_rels/.rels': root_rels, 'xl/workbook.xml': workbook,
             'xl/_rels/workbook.xml.rels': workbook_rels, 'xl/styles.xml': stylesheet}
    for i, (_name, xml) in enumerate(sheets, start=1):
        parts[f'xl/worksheets/sheet{i}.xml'] = xml
    return zip_bytes(parts)


async def presentation_picture(files, user, messages):
    """Only use image bytes supplied by the person or resolved by the chat's file access check."""
    import base64
    from binascii import Error
    latest = next((m for m in reversed(messages or []) if isinstance(m, dict) and m.get('role') == 'user'), {})
    parts = latest.get('content')
    for part in [*(parts if isinstance(parts, list) else []), *(files or [])]:
        if not isinstance(part, dict) or part.get('type') not in ('image', 'image_url', 'input_image'):
            continue
        url = part.get('image_url') or part.get('url')
        url = url.get('url') if isinstance(url, dict) else url
        if isinstance(url, str) and re.match(r'^data:image/(?:png|jpeg|gif|webp);base64,', url, re.I):
            try:
                return io.BytesIO(base64.b64decode(url.split(',', 1)[1], validate=True))
            except Error:
                continue
    if files and user:
        accessible = ACCESSIBLE_FILES
        if accessible is None:
            from open_webui.tools.builtin import _get_accessible_chat_files as accessible
        for item, stored in await accessible(chat_files(files), user):
            name = item.get('name') or stored.filename or ''
            if name.lower().endswith(('.jpg', '.jpeg', '.png', '.gif', '.webp')):
                path = stored_path(stored)
                if path:
                    return path
    return None


def slide_lines(text, font, width):
    """Wrap using glyph advances, including a word wider than the placeholder."""
    from bisect import bisect_right
    start = 0
    while start < len(text):
        end = min(len(text), start + 256)
        if font.getlength(text[start:end]) > width:
            count = bisect_right(range(1, end - start + 1), width,
                                 key=lambda size: font.getlength(text[start:start + size]))
            end = start + max(1, count)
        if end < len(text) and not text[end].isspace():
            space = text.rfind(' ', start, end)
            if space > start:
                end = space
        yield text[start:end].rstrip()
        start = end
        while start < len(text) and text[start].isspace():
            start += 1


SLIDE_BODY_MIN = 14  # points: the smallest body text a slide is given before it continues


def pptx_bytes(text: str, picture=None) -> bytes:
    """Editable widescreen slides. Measure text in points before allocating each placeholder."""
    try:
        from pptx import Presentation
    except ImportError:
        raise FormatRefused(say(NO_PPTX))
    from PIL import Image, ImageFont, UnidentifiedImageError
    from pptx.enum.text import MSO_ANCHOR, MSO_AUTO_SIZE, PP_ALIGN
    from pptx.enum.dml import MSO_THEME_COLOR
    from pptx.enum.shapes import MSO_SHAPE
    from pptx.oxml.xmlchemy import OxmlElement
    from pptx.util import Inches, Pt
    deck = Presentation()
    deck.slide_width, deck.slide_height = Inches(40 / 3), Inches(7.5)
    art = None
    if picture is not None:
        try:
            with Image.open(picture) as source:
                width, height = source.size
                if source.format in ('JPEG', 'PNG', 'GIF'):
                    source.verify()
                    art = picture
                else:
                    art = io.BytesIO()
                    source.convert('RGBA').save(art, 'PNG')
        except (OSError, UnidentifiedImageError, Image.DecompressionBombError):
            art = None

    sections, current = [], None
    in_notes = False
    blocks = [(kind, value) for kind, value in md_blocks(text) if kind in ('break', 'rule') or value]
    # Slides are the highest heading level the deck repeats (a lone # above them is its title slide); a
    # deeper heading is a bold line on its slide (acceptance 2026-11-30: each # and ## became a slide).
    levels = [int(kind[1]) for kind, _ in blocks if kind in ('h1', 'h2', 'h3')]
    slide_level = min([level for level in levels if levels.count(level) > 1] or levels or [1])
    for block_index, (kind, value) in enumerate(blocks):
        if kind == 'rule':  # a rule on a slide is nothing, never a new slide
            continue
        if kind == 'break':
            current = None
            in_notes = False
            continue
        if (kind == 'h2' and block_index == 1 and blocks[0][0] == 'h1' and
                (len(blocks) == 2 or blocks[2][0] in ('break', 'rule'))):
            # A subtitle before the first slide break or rule belongs on the cover.
            current[1].append((value, False, False))
            continue
        if kind in ('h1', 'h2', 'h3') and int(kind[1]) <= slide_level:
            current = [value, [], []]
            sections.append(current)
            in_notes = False
            continue
        if not value:
            continue
        if current is None:
            current = ['', [], []]
            sections.append(current)
        if kind in ('h2', 'h3'):
            current[1].append((value, False, True))
            in_notes = False
            continue
        line = '   '.join(value) if kind == 'row' else value.removeprefix('• ')
        note = re.match(r'^(?:speaker notes?|notes?|note del relatore|note oratore)\s*:\s*(.*)$', line, re.I)
        if note:
            in_notes = True
            line = note[1]
        if in_notes:
            current[2].append(line)
        else:
            current[1].append((line, kind == 'item', False))

    fonts, wrapped = {}, {}
    def measured(text, size, width, bold=False):
        key = size, bold
        if key not in fonts:
            try:
                fonts[key] = ImageFont.truetype(os.path.join(FONT_DIR, PDF_FONTS['Body']['B' if bold else '']), size)
            except OSError:
                fonts[key] = ImageFont.load_default(size=size)
        if (text, size, width, bold) not in wrapped:
            wrapped[text, size, width, bold] = list(slide_lines(text, fonts[key], width))
        return list(wrapped[text, size, width, bold])

    def place(shape, left, top, width, height):
        shape.left, shape.top, shape.width, shape.height = map(Pt, (left, top, width, height))
        frame = shape.text_frame
        frame.word_wrap = False  # explicit, measured line breaks also survive a font substitution
        frame.auto_size = MSO_AUTO_SIZE.NONE
        frame.vertical_anchor = MSO_ANCHOR.TOP
        frame.margin_left = frame.margin_right = frame.margin_top = frame.margin_bottom = Pt(0)
        return frame

    def paragraph(p, lines, size, bullet=False, heading=False):
        p.text = '\v'.join(lines)
        p.font.name, p.font.size, p.font.bold = 'Arial', Pt(size), heading
        p.font.color.theme_color = MSO_THEME_COLOR.TEXT_1
        p.alignment = PP_ALIGN.LEFT
        p.line_spacing, p.space_before, p.space_after = Pt(size + 7), Pt(0), Pt(9)
        props = p._p.get_or_add_pPr()
        marker = OxmlElement('a:buChar' if bullet else 'a:buNone')
        if bullet:
            props.set('marL', str(Pt(26)))
            props.set('indent', str(-Pt(23)))
            marker.set('char', '•')
        props.insert_element_before(marker, 'a:tabLst', 'a:defRPr', 'a:extLst')

    for index, (title, items, notes) in enumerate(sections or [['', [], []]]):
        cover = index == 0
        size = 40 if cover else 32
        available = 555 if cover and art else 852
        title_lines = measured(title, size, available, bold=True)
        if len(title_lines) > 2:
            size = 24
            title_lines = measured(title, size, available, bold=True)
        # An unusually long title continues verbatim across slides.
        groups = [title_lines[k:k + 3] for k in range(0, len(title_lines), 3)] or [[]]
        def page(title_group, is_cover):
            slide = deck.slides.add_slide(deck.slide_layouts[0 if is_cover else 1])
            with_art = is_cover and art is not None
            top = 145 if is_cover else 46
            if is_cover:
                background = slide.background.fill
                background.solid()
                background.fore_color.theme_color = MSO_THEME_COLOR.BACKGROUND_2
            rule = slide.shapes.add_shape(MSO_SHAPE.RECTANGLE, Pt(52), Pt(top - 19),
                                          Pt(92 if is_cover else 34), Pt(3))
            rule.fill.solid()
            rule.fill.fore_color.theme_color = MSO_THEME_COLOR.ACCENT_1
            rule.line.fill.background()
            text_width = 555 if with_art else 852
            title_height = max(1, len(title_group)) * (size + 7) + 12
            frame = place(slide.shapes.title, 52, top, text_width, title_height)
            paragraph(frame.paragraphs[0], title_group, size, heading=True)
            body_top = top + title_height + 20
            body_height = 492 - body_top
            body = place(slide.placeholders[1], 52, body_top, text_width, body_height)
            if with_art:
                scale = min(268 / width, 390 / height)
                w, h = width * scale, height * scale
                slide.shapes.add_picture(art, Pt(625 + (268 - w) / 2), Pt((540 - h) / 2), Pt(w), Pt(h))
            return slide, body, text_width, body_height
        for group_index, group in enumerate(groups):
            slide, body, text_width, remaining = page(group, cover and group_index == 0)
        if notes:
            slide.notes_slide.notes_text_frame.text = '\n'.join(notes)
        # A slide's content fits its slide: a smaller readable size, then two columns; only what
        # cannot fit at the minimum size continues on a slide titled «Title (2)».
        def used(entries, size, width):
            return sum(len(measured(line, size, width - (30 if bullet else 4), bold)) * (size + 7) + 9
                       for line, bullet, bold in entries)
        column = (text_width - 24) / 2
        fit = None
        for columns, candidate in [(1, 22), (1, 20), (1, 18), *((2, size) for size in (22, 20, 18, 16, SLIDE_BODY_MIN)),
                                   (1, 16), (1, SLIDE_BODY_MIN)]:
            if columns == 1:
                if used(items, candidate, text_width) <= remaining:
                    fit = candidate, len(items)
                    break
                continue
            heights = [0]
            for item in items:
                heights.append(heights[-1] + used([item], candidate, column))
            split = min(range(1, len(items)), default=None, key=lambda k: max(heights[k], heights[-1] - heights[k]))
            if split and max(heights[split], heights[-1] - heights[split]) <= remaining:
                fit = candidate, split
                break
        if fit:
            body_size, split = fit
            if split < len(items):
                shape = slide.placeholders[1]
                second = slide.shapes.add_textbox(0, 0, 0, 0)
                place(second, shape.left.pt + column + 24, shape.top.pt, column, shape.height.pt)
                shape.width = Pt(column)
                for frame, part in ((body, items[:split]), (second.text_frame, items[split:])):
                    for n, (line, bullet, bold) in enumerate(part):
                        p = frame.paragraphs[0] if n == 0 else frame.add_paragraph()
                        paragraph(p, measured(line, body_size, column - (30 if bullet else 4), bold), body_size,
                                  bullet=bullet, heading=bold)
                continue
        body_size = fit[0] if fit else SLIDE_BODY_MIN
        line_height = body_size + 7
        fresh = True
        more = 1
        for line, bullet, bold in items:
            lines = measured(line, body_size, text_width - (30 if bullet else 4), bold)
            while lines:
                capacity = int((remaining - 9) // line_height)
                if capacity <= 0:
                    more += 1
                    last = groups[-1]
                    slide, body, text_width, remaining = page(last[:-1] + [f'{last[-1]} ({more})'] if last else [], False)
                    fresh = True
                    continue
                chunk, lines = lines[:capacity], lines[capacity:]
                p = body.paragraphs[0] if fresh else body.add_paragraph()
                paragraph(p, chunk, body_size, bullet=bullet, heading=bold)
                remaining -= len(chunk) * line_height + 9
                fresh = False
                bullet = False
    buffer = io.BytesIO()
    deck.save(buffer)
    return buffer.getvalue()


def epub_inline(runs: list) -> str:
    """Runs as XHTML: bold, italic, code and links kept, the text escaped."""
    out = []
    for text, bold, italic, code, link in runs:
        piece = xml_escape(text)
        if code:
            piece = f'<code>{piece}</code>'
        if italic:
            piece = f'<em>{piece}</em>'
        if bold:
            piece = f'<strong>{piece}</strong>'
        if link:
            piece = f'<a href="{xml_escape(link, {chr(34): "&quot;"})}">{piece}</a>'
        out.append(piece)
    return ''.join(out)


def epub_page(title: str, body: str, lang: str) -> str:
    return ('<?xml version="1.0" encoding="utf-8"?>\n<!DOCTYPE html>\n'
            f'<html xmlns="http://www.w3.org/1999/xhtml" xmlns:epub="http://www.idpf.org/2007/ops" xml:lang="{lang}" lang="{lang}">'
            f'<head><meta charset="utf-8"/><title>{xml_escape(title)}</title></head><body>\n{body}\n</body></html>\n')


def epub_bytes(text: str) -> bytes:
    """An EPUB 3 book from the model's Markdown (live test 2026-11-30, item 17): the first # heading is the
    title, each ## heading (each # heading when there are no ##) starts a chapter, the text before the first
    chapter is the opening page. A zip with `mimetype` first and stored, META-INF/container.xml, the package
    (OPF) listing every chapter in reading order, a nav document and one XHTML file per chapter."""
    blocks = md_document(text)
    headings = [b for b in blocks if b[0] == 'heading']
    split = 2 if any(b[1] == 2 for b in headings) else 1
    title = next((plain(b[2]) for b in headings if b[1] == 1), '') or next((plain(b[2]) for b in headings), '') or 'Book'
    lang = 'en' if earendel_english() else 'it'
    chapters, current = [], None
    for block in blocks:
        if block[0] == 'heading' and block[1] == split:
            current = [plain(block[2]), []]
            chapters.append(current)
        if block[0] == 'heading' and block[1] == 1 and split == 2 and plain(block[2]) == title:
            continue
        if current is None:
            current = ['', []]
            chapters.append(current)
        kind = block[0]
        if kind == 'heading':
            level = min(block[1], 6)
            current[1].append(f'<h{level}>{epub_inline(block[2])}</h{level}>')
        elif kind == 'lines':
            current[1].append('<p>' + '<br/>'.join(epub_inline(runs) for runs in block[1]) + '</p>')
        elif kind == 'item':
            label = f'{xml_escape(block[2])} ' if block[2] else '\u2022 '
            current[1].append(f'<p class="item">{label}{epub_inline(block[3])}</p>')
        elif kind == 'table':
            rows = ''.join('<tr>' + ''.join(f'<td>{epub_inline(md_runs(cell))}</td>' for cell in row) + '</tr>' for row in block[1])
            current[1].append(f'<table>{rows}</table>')
        elif kind == 'code':
            current[1].append(f'<pre><code>{xml_escape(block[1])}</code></pre>')
        elif kind in ('rule', 'break'):
            current[1].append('<hr/>')
    chapters = [c for c in chapters if c[0] or c[1]] or [[title, ['<p></p>']]]
    identifier = 'urn:uuid:' + str(uuid.uuid5(uuid.NAMESPACE_URL, 'earendel-epub:' + hashlib.sha256(text.encode('utf-8')).hexdigest()))
    files = [(f'chapter-{n}.xhtml', name or title) for n, (name, _body) in enumerate(chapters, start=1)]
    manifest = ''.join(f'<item id="c{n}" href="{href}" media-type="application/xhtml+xml"/>'
                       for n, (href, _name) in enumerate(files, start=1))
    spine = ''.join(f'<itemref idref="c{n}"/>' for n in range(1, len(files) + 1))
    opf = ('<?xml version="1.0" encoding="utf-8"?>\n'
           '<package xmlns="http://www.idpf.org/2007/opf" version="3.0" unique-identifier="book-id">'
           '<metadata xmlns:dc="http://purl.org/dc/elements/1.1/">'
           f'<dc:identifier id="book-id">{identifier}</dc:identifier><dc:title>{xml_escape(title)}</dc:title>'
           f'<dc:language>{lang}</dc:language><meta property="dcterms:modified">2000-01-01T00:00:00Z</meta></metadata>'
           f'<manifest><item id="nav" href="nav.xhtml" media-type="application/xhtml+xml" properties="nav"/>{manifest}</manifest>'
           f'<spine>{spine}</spine></package>\n')
    links = ''.join(f'<li><a href="{href}">{xml_escape(name)}</a></li>' for href, name in files)
    nav = epub_page(title, f'<nav epub:type="toc" id="toc"><h1>{xml_escape(title)}</h1><ol>{links}</ol></nav>', lang)
    container = ('<?xml version="1.0" encoding="utf-8"?>\n'
                 '<container version="1.0" xmlns="urn:oasis:names:tc:opendocument:xmlns:container"><rootfiles>'
                 '<rootfile full-path="OEBPS/content.opf" media-type="application/oebps-package+xml"/></rootfiles></container>\n')
    buffer = io.BytesIO()
    with zipfile.ZipFile(buffer, 'w') as archive:
        archive.writestr(zipfile.ZipInfo('mimetype', (2000, 1, 1, 0, 0, 0)), b'application/epub+zip', compress_type=zipfile.ZIP_STORED)
        parts = {'META-INF/container.xml': container, 'OEBPS/content.opf': opf, 'OEBPS/nav.xhtml': nav}
        for (href, name), (_name, body) in zip(files, chapters):
            parts[f'OEBPS/{href}'] = epub_page(name, '\n'.join(body), lang)
        for name, body in parts.items():
            archive.writestr(zipfile.ZipInfo(name, (2000, 1, 1, 0, 0, 0)), body.encode('utf-8'), compress_type=zipfile.ZIP_DEFLATED)
    return buffer.getvalue()


def column_name(index: int) -> str:
    name = ""
    index += 1
    while index:
        index, remainder = divmod(index - 1, 26)
        name = chr(65 + remainder) + name
    return name


def zip_bytes(parts: dict[str, str]) -> bytes:
    buffer = io.BytesIO()
    with zipfile.ZipFile(buffer, "w", compression=zipfile.ZIP_DEFLATED) as archive:
        for name, body in parts.items():
            archive.writestr(name, body.encode("utf-8"))
    return buffer.getvalue()



# The tools as the model reads them in the English app (Open WebUI builds each tool's description from
# its docstring when it loads this module), the same parameters in the same order.
TOOL_DOCS_EN = {
    'continue_in_workspace': """Continue the original request in a local project when the single-file tool cannot deliver it.
Choose this only if fulfilling the user's request needs project tools or multiple files.""",
    'search_document': """Search an exact text in the documents attached to the chat and count the occurrences, with the lines found. In a table it also gives the exact sums of the numeric columns of the lines found. Always use it to count, list every time something appears or add up data from an attached document: answer from the result, do not count by eye.
:param text: The text to search for, for example the name of a company or a person; in a table, a column's name takes all the rows
:param also: Optional: a second text that must be on the same line, for example a year such as 2016
:param ignore_case: Whether to ignore upper and lower case (usually yes)
:param offset: Optional: how many lines found to skip, to read the rest of a partial result
:param last: Optional: show only the last N lines found
:param where: Optional, tables only: keeps the rows that meet conditions "column operator value" separated by ";", with = != > >= < <= and a number, a date (dd/mm/yyyy or today) or a text, for example "Amount > 100; Date < today"
""",
    'query_table': """Answers from an attached table (CSV, TSV, Excel, XML) of any size without reading all of it: without sql it gives the columns, types and first rows; with sql it runs a SELECT (DuckDB) on all the rows and gives exact results. Use it for every total, count, ranking, filter or grouping by date on a table, and answer from the result. If there is a currency column, filter or group by currency; if the result carries a warning, report it.
:param sql: A SELECT on table t (in an Excel file, on the sheet names given by the card), column names in double quotes, for example SELECT "Customer", sum("Amount") FROM t GROUP BY ALL ORDER BY 2 DESC LIMIT 10; dates: "Due date" < today() - INTERVAL 90 DAY
:param file: File name for a SELECT with multiple attached tables. Without SQL or a name, shows the first card.
:param limit: Optional: how many rows to show, at most 200
""",
    'write_file': """Creates a file in the chat, ready to open and download. Use it every time a file of any type needs to be created, saved or exported.
:param path: Only for an exact TXT from a block leave this argument out; in the other cases the file's name, for example note.txt, report.pdf, data.xlsx or code/script.py; to change a file already made in this chat use the same name: it replaces it
:param content: The complete content. Only for an exact TXT export from a block, leave this argument out: the text is already in the request. In the other cases it is required. For pdf, docx, pptx and epub write the text in Markdown (# headings, **bold**, *italic*, - lists and 1. numbered lists, | a | b | tables, [text](link), ``` for code, a --- line for a rule, a [pagebreak] line for a new page or slide): the tool makes the real file. For speaker notes, add “Notes:” after the slide text. In epub each ## heading is a chapter. In pptx each ## heading is a slide; ### is a sub-heading on it. For xlsx and csv, CSV rows or a Markdown table; in xlsx numbers, amounts, percentages and dates stay numbers, a cell starting with = is a formula (for example =SUM(B2:B6) for a total) and each table under its own # heading becomes a sheet with that name.
""",
}
if earendel_english():
    for _name, _doc in TOOL_DOCS_EN.items():
        getattr(Tools, _name).__doc__ = _doc

if __name__ == "__main__":
    name, payload = prepare("note/ciao.txt", "ciao àèé\n")
    assert name == "ciao.txt"
    assert payload == "ciao àèé\n".encode()
    _name, pdf = prepare("relazione.pdf", "Titolo\n\nUna riga con àèéìòù.")
    assert pdf.startswith(b"%PDF-1.") and b"%%EOF" in pdf
    _name, docx = prepare("lettera.docx", "Ciao Utente\nSeconda riga")
    with zipfile.ZipFile(io.BytesIO(docx)) as archive:
        assert "Ciao Utente" in archive.read("word/document.xml").decode()
    _name, sheet = prepare("dati.xlsx", "nome,città\nAda,Torino")
    with zipfile.ZipFile(io.BytesIO(sheet)) as archive:
        assert "Torino" in archive.read("xl/worksheets/sheet1.xml").decode()
    assert prepare("../segreto.txt", "no")[0] == "segreto.txt"
    try:
        prepare("..", "no")
    except ValueError as error:
        assert "nome di file" in str(error)
    else:
        raise SystemExit("path was accepted")
    import asyncio

    calls = {"n": 0}

    async def fake_store(name, payload, user):
        calls["n"] += 1
        await asyncio.sleep(0.05)
        return "file-1"

    original = store
    store = fake_store
    WRITTEN.clear()
    IN_FLIGHT.clear()
    try:
        tool = Tools()
        meta = {"message_id": "msg"}
        user = {"id": "user", "email": "a@earendel.local", "name": "Ada"}

        async def both():
            return await asyncio.gather(
                tool.write_file("ciao.txt", "ciao àèé\n", __user__=user, __metadata__=meta),
                tool.write_file("ciao.txt", "ciao àèé\n", __user__=user, __metadata__=meta),
            )

        first, second = asyncio.run(both())
        assert first == second
        assert calls["n"] == 1

        calls["n"] = 0
        WRITTEN.clear()
        IN_FLIGHT.clear()
        started = asyncio.Event()

        async def blocking_store(name, payload, user):
            calls["n"] += 1
            if calls["n"] == 1:
                started.set()
                await asyncio.sleep(30)
            return "file-2"

        store = blocking_store

        async def cancelled_owner():
            owner = asyncio.create_task(
                tool.write_file("ciao.txt", "ciao àèé\n", __user__=user, __metadata__=meta)
            )
            await started.wait()
            waiter = asyncio.create_task(
                tool.write_file("ciao.txt", "ciao àèé\n", __user__=user, __metadata__=meta)
            )
            for _ in range(20):
                await asyncio.sleep(0)
                if any(IN_FLIGHT.values()):
                    break
            else:
                raise SystemExit("nessuno attende il salvataggio")
            owner.cancel()
            try:
                await owner
            except asyncio.CancelledError:
                pass
            else:
                raise SystemExit("la cancellazione non è uscita")
            waited = await asyncio.wait_for(waiter, 1)
            assert "non è riuscito" in waited
            assert not IN_FLIGHT
            again = await tool.write_file(
                "ciao.txt", "ciao àèé\n", __user__=user, __metadata__=meta
            )
            assert json.loads(again)["ok"] is True
            assert calls["n"] == 2

        asyncio.run(cancelled_owner())
    finally:
        store = original
    print("ok")
