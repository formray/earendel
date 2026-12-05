"""Bound requests without guessing which facts matter.

Only when the history exceeds its budget, repeated assistant prose may be compacted with an
explicit repetition count. User messages, tool exchanges and multimodal messages are
kept intact. If the request still does not fit, reject it explicitly instead
of silently deleting the question, decisions, or history. Saved chats never
change. UTF-8 bytes are a conservative text-token bound, not a tokenizer.
"""

import asyncio
import copy
import hashlib
import json
import os
import re
import sys
import time
from datetime import datetime, timedelta

from reasoning import _text_of, apply_request, choose
from file_contract import requested_file, SKILL_INPUT_ERROR, SKILL_UNAVAILABLE, skill_input_error, skill_unavailable
from frontend_prototype import FRONTEND_ID, FRONTEND_INSTRUCTION, FRONTEND_INSTRUCTION_EN
from developer_intent import developer_request

try:  # next to Open WebUI in the chat bundle (scripts/earendel_tabular.py)
    import earendel_tabular
except ImportError:  # an older bundle: no figures computed
    earendel_tabular = None

CHAT_NUM_CTX = 262144  # the profile; pin-chat-models writes the Mac's value here
REPLY_RESERVE = min(4096, CHAT_NUM_CTX // 4)
# Additional room for the model's chat template and provider-added metadata.
PROMPT_BUDGET = CHAT_NUM_CTX - REPLY_RESERVE - 1024
# Medium and Heavy at 262144 (founder decision 2026-10-29); Light, Gemma 4 E4B since 2026-11-29, is served at 32768
# (founder, 2026-11-25; engine catalog.rs LIGHT_CTX), so its prompt must fit there.
MODEL_NUM_CTX = {"qwen3.5:9b": 32768, "qwen3.8:27b": 262144, "qwen3.6:35b-coding": 262144}


def prompt_budget(model=None):
    context = MODEL_NUM_CTX.get(model, 262144)  # any other model (vision) too: 256K is the minimum
    return context - min(4096, context // 4) - 1024


IMAGE_RESERVE = 4096
TOO_LONG = (
    "Questa richiesta supera il contesto disponibile. La conversazione originale "
    "è conservata: apri una nuova chat con i passaggi necessari oppure allega il "
    "testo come documento. Non ho eliminato parti della domanda per rispondere."
)
DEVELOPER_HOST_REQUIRED = ('Questo progetto richiede il controller locale Earendel aggiornato. '
                           'Avvia la richiesta nella app Earendel; questa WebUI diretta non può '
                           'creare, compilare o avviare il progetto. Nessun artefatto è stato creato.')


def estimate_text(value):
    if value is None:
        return 0
    if not isinstance(value, str):
        value = json.dumps(value, ensure_ascii=False, separators=(",", ":"))
    return len(value.encode("utf-8"))


def estimate_messages(messages):
    total = 0
    for message in messages:
        if not isinstance(message, dict):
            total += estimate_text(message)
            continue
        total += 16
        for key, value in message.items():
            if key == "content" and isinstance(value, list):
                for part in value:
                    if isinstance(part, dict) and part.get("type") in ("image", "image_url", "input_image"):
                        total += IMAGE_RESERVE
                    else:
                        total += estimate_text(part)
            else:
                total += estimate_text(value)
    return total


def text_of(message):
    content = message.get("content")
    if isinstance(content, str):
        return content
    if isinstance(content, list):
        return "\n".join(str(p.get("text", "")) for p in content if isinstance(p, dict))
    return str(content or "")


def compact_repetitions(text):
    # Never rewrite code or indentation-sensitive data. Long unique prose is
    # also retained; no keywords, head/tail clipping, or guessed salience.
    if not re.fullmatch(r"[\w .,!?'’\n–—-]+", text) or re.search(r"(?m)^(?:    |\t)", text):
        return text
    chunks = re.findall(r"[^.!?\n]+[.!?\n]+\s*|[^.!?\n]+$", text)
    if "".join(chunks) != text:
        return text
    result = []
    i = 0
    while i < len(chunks):
        end = i + 1
        while end < len(chunks) and chunks[end] == chunks[i]:
            end += 1
        count = end - i
        # Only complete multiword sentences qualify. An unmarked repetitive token stream
        # (numeric samples, a command, or a program) can itself be the requested data.
        if (count >= 4 and len(chunks[i]) * count > 200
                and re.fullmatch(r"[^\W\d_]+(?: [^\W\d_]+)+[.!?]", chunks[i].strip())):
            result.append(chunks[i].rstrip() + f" [Ripetizione consecutiva identica: {count} volte.]\n")
        else:
            result.extend(chunks[i:end])
        i = end
    compacted = "".join(result)
    return compacted if len(compacted) < len(text) else text


def file_groups(body):
    groups = []
    files = body.get("files")
    if isinstance(files, list):
        groups.append(files)
    metadata = body.get("metadata")
    if isinstance(metadata, dict) and isinstance(metadata.get("files"), list):
        groups.append(metadata["files"])
    for message in body.get("messages") or []:
        if isinstance(message, dict) and isinstance(message.get("files"), list):
            groups.append(message["files"])
    return groups


def mark_full_file_context(body):
    """Attached files are already extracted. Do not spend a generation searching them.

    The window's default upload mode is focused, which asks the chat model for
    retrieval queries before it answers. Earendel keeps the extracted text, so
    every file is marked full context. Images are left alone.
    """
    marked = False
    for group in file_groups(body):
        for item in group:
            if isinstance(item, dict) and item.get("type") == "file":
                item["context"] = "full"
                marked = True
    return marked


# Attached documents (final25, register 184: every file went whole, 16.6 thousand tokens, first word at
# 255 s). A small one goes whole, exact and fast; a large one is searched once its index is ready; while
# a large one's index is still being built (on the CPU it took 3 minutes) the answer comes from its
# first pages.
SMALL_FILE_CHARS = 24_000
FIRST_PAGES_CHARS = 16_000
# Live final27m: a pointed question on 121 KB of text with planted facts. Once indexed, a text up to
# this size goes whole whatever the question: about 50 thousand tokens, near a minute of prefill on
# Heavy (about 925 tokens/s measured, final27k), cached for the follow-ups. Past it, it is searched
# and the answer says so.
WHOLE_FILE_CHARS = 160_000
ATTACHED_NOTE = ("<earendel>A document is attached to this message: its text is in front of you or searchable with "
                 "search_document. Answer from it; never ask the person to attach it or paste it again.</earendel>")
READING_LINE = "Sto ancora leggendo il documento: rispondo dalle prime pagine."


async def may_read(found, user):
    """Whether `user` (the filter's __user__) may read the uploaded file `found`, by Open WebUI's own
    rule: an admin, the owner, or access through a knowledge base, model, channel or shared chat
    (has_access_to_file, which leaves ownership to the caller). The filter puts a table's text in the
    prompt itself, outside Open WebUI's check of the file item, so it checks here (security review
    2026-11-03). No user, no read."""
    if not isinstance(user, dict) or not user.get("id"):
        return False
    if user.get("role") == "admin" or getattr(found, "user_id", None) == user["id"]:
        return True
    try:
        from open_webui.models.users import Users
        from open_webui.utils.access_control.files import has_access_to_file
        person = await Users.get_user_by_id(user["id"])
        return bool(person) and bool(await has_access_to_file(found.id, "read", person))
    except Exception:
        return False


async def file_record(file_id, user=None):
    """{'status', 'content'} of an uploaded file from Open WebUI's own records, None when unknown or
    when `user` may not read it. The status is Open WebUI's: pending, processing, completed or failed
    (routers/files.py)."""
    try:
        from open_webui.models.files import Files
        found = await Files.get_file_by_id(file_id)
    except Exception:
        return None
    if not found or not await may_read(found, user):
        return None
    data = found.data if isinstance(found.data, dict) else {}
    name = found.filename or ""
    table = earendel_tabular is not None and earendel_tabular.is_table_name(name)
    return {"status": data.get("status"), "content": data.get("content") or "", "name": name,
            "original": _original_text(found) if name.lower().endswith(TABLE_SUFFIXES) else None,
            "path": _stored_path(found) if table else None}


TABLE_SUFFIXES = (".csv", ".tsv")
TABLE_CHARS = 4_000_000
# A table larger than SMALL_FILE_CHARS goes as its header and first rows, about 2,000 tokens, with the
# exact figures and search_document for the rest (live final28f: 177,615 tokens, no answer in 10 min).
TABLE_SAMPLE_CHARS = 6_000


# A table's file item becomes a text item (its card or sample) but keeps its file id here: Open
# WebUI's reader of the chat's files keeps only items of type "file", so the chat's tools turn it
# back into one (write_file_tool.chat_files). Live final28h: query_table found «no table attached».
FILE_ID_KEY = "earendel_file_id"
# The host's table engine (path, name -> card or None); tests replace it.
HOST_TABLE = None
QUERY_NOTE = ("<earendel>Each attached table is described by its card: columns, types, ranges and first rows; its "
              "other rows are not in front of you. For any total, count, ranking, filter or date bucket call query_table "
              "with one SQL SELECT over all rows and answer only from its exact result, saying which query gave it. "
              "Never estimate from the first rows. If query_table fails or is not available, say plainly that the "
              "table could not be queried and give no figure.</earendel>")


CARD_WAIT_S = 45
# An open question (insights, advice, an analysis) cites several figures: each from its own query,
# grouped as its sentence says (live final28k: single invoices quoted as clients' totals).
OPEN_QUESTION = re.compile(r"\b(insight\w*|consigl\w*|analisi|analizz\w*|suggeriment\w*|suggeris\w*|cosa\s+not\w*|"
                           r"strategi\w*|priorit\w*|riassun\w*|advice|recommend\w*|analy[sz]\w*|summar\w*)\b", re.I)
OPEN_REMINDER = (" [Per una domanda aperta: una query per ogni cifra che citerai, raggruppata come la frase la presenta "
                 "(un totale per cliente: GROUP BY cliente; una singola fattura: dillo), e la valuta della riga.]")
UNPREPARED_LINE = "Non riesco a preparare la tabella"
UNPREPARED_NOTE = ("<earendel>Non è stato possibile preparare una tabella allegata. Inizia la risposta con questa frase esatta, "
                   "usando il motivo indicato nell’allegato: «{line}: <motivo>». Non dare cifre tratte dalla tabella.</earendel>")
PARTIAL_NOTE = ("<earendel>Hai davanti solo una parte di un documento allegato. Inizia la risposta esattamente "
                "con questa frase: «{line}»</earendel>")
# At the end of the person's message on a table turn: local models weigh the last words of the turn
# far more than the system note. Live final28i: on follow-ups Heavy wrote totals without calling
# query_table («Residuo totale 3.969.968,08 €», true 2.959.459.212,91) and the guard refused them.
TABLE_REMINDER = ("\n\n[Earendel: le righe della tabella allegata non sono qui. Per ogni cifra chiama query_table "
                  "con una SELECT e rispondi solo dal suo risultato; se c'è una colonna di valuta, filtra o raggruppa per valuta.]")


def _card(path, name):
    return earendel_tabular.host_table(path, name, timeout=CARD_WAIT_S)


def _stored_path(found):
    """Where Open WebUI keeps the uploaded file on this Mac; None when unknown."""
    try:
        from open_webui.storage.provider import Storage
        return Storage.get_file(found.path)
    except Exception:
        return None


def _original_text(found):
    """An uploaded table's own text, read through Open WebUI's storage; None when unreadable or larger
    than TABLE_CHARS (figures over the first part of a table would be wrong totals)."""
    try:
        from open_webui.storage.provider import Storage
        path = Storage.get_file(found.path)
        if os.path.getsize(path) > TABLE_CHARS:
            return None
        with open(path, "rb") as handle:
            raw = handle.read(TABLE_CHARS)
    except Exception:
        return None
    for encoding in ("utf-8-sig", "cp1252"):
        try:
            return raw.decode(encoding)
        except UnicodeDecodeError:
            continue
    return None


# A question about the whole document (a summary, a count or a total, every row, a comparison) is
# answered wrong and sure of itself from three retrieved pieces: generic words only.
WHOLE_DOCUMENT = re.compile(
    r"\b(?:riassum\w*|riassunt\w*|sintes\w*|sommari\w*|panoramic\w*|quant[ie]|cont\w*\s+(?:le|i|gli|quant)\w*|"
    r"total\w*|somm[ae]|media|medie|elenc\w*\s+(?:tutt|ogni)\w*|tutt[ie]|ogni|ciascun\w*|confront\w*|differenz\w*|"
    r"summar\w*|overview|how\s+many|count|total|sum|average|every|all\s+the|compare\w*|differences?)\b",
    re.IGNORECASE)
PARTIAL_LINE = "Ho letto solo le parti pertinenti del documento."


def asks_whole_document(question):
    """Whether the question is about the whole document rather than one point in it."""
    return isinstance(question, str) and bool(WHOLE_DOCUMENT.search(question))


def fits_whole(content, model=None, count=1):
    """Whether the text fits half the prompt at the same UTF-8 bound used for messages."""
    share = prompt_budget(model) // (2 * count)
    return len(content) <= share and estimate_text(content) <= share


# Room left for the conversation and the question when an attached text takes the rest of the prompt.
CONVERSATION_ROOM = 32_768


def fits_prompt(content, model=None, count=1):
    """Whether the text fits the whole prompt less CONVERSATION_ROOM, its share of it with several files.
    Gate 0.5.0 (2026-12-05, A7): beside Qwen4 at 256K the documents model indexes on the CPU, minutes
    for a long text, so a text the long context holds goes whole rather than waiting for its index."""
    room = prompt_budget(model) // count - CONVERSATION_ROOM
    return room > 0 and len(content) <= room and estimate_text(content) <= room


async def choose_file_context(body, lookup=None, question=None, tables=None, user=None, deferred_sizes=None, readers=None):
    """Each attached file as the answer should read it: {'reading': still being indexed, answered from
    its first pages; 'partial': a question about the whole document answered from its pieces}. The
    figures of each attached table (earendel_tabular.figures) are added to `tables` when given."""
    lookup = lookup or (lambda file_id: file_record(file_id, user))
    whole = asks_whole_document(question)
    model = body.get("model")
    found = {"reading": False, "partial": False}
    seen = {}
    # Group references without retaining the extracted contents of every upload in memory.
    attachments = {}
    for group in file_groups(body):
        for index, item in enumerate(group):
            if isinstance(item, dict) and item.get("type") == "file":
                file_id = item.get("id")
                attachments.setdefault(file_id if isinstance(file_id, str) else None, []).append((group, index))
    count = max(1, len(attachments))
    share = prompt_budget(model) // (2 * count)
    for file_id, positions in attachments.items():
        record = await lookup(file_id) if file_id else None
        if readers is not None and file_id:
            # Keep only capability names from this already authorized lookup, never file contents.
            first_group, first_index = positions[0]
            name = first_group[first_index].get("name") or (record or {}).get("name") or ""
            methods = []
            csv_source = name.lower().endswith(TABLE_SUFFIXES) and (record or {}).get("path")
            if record and (record.get("content") or record.get("original") or csv_source):
                methods.append("search_document")
            if record and earendel_tabular is not None and earendel_tabular.is_table_name(name):
                methods.append("query_table")
            readers[file_id] = methods
        cards = {}
        for group, index in positions:
            item = group[index]
            if item.get("type") != "file":  # The body and metadata can share the same list.
                continue
            content = record.get("content", "") if isinstance(record, dict) else None
            original = record.get("original") if isinstance(record, dict) else None
            name = item.get("name") or (record.get("name") if isinstance(record, dict) else "") or ""
            small = isinstance(original, str) and len(original) <= SMALL_FILE_CHARS and estimate_text(original) <= share
            if earendel_tabular is not None and earendel_tabular.is_table_name(name) and not small \
                    and isinstance(record, dict) and record.get("path"):
                # A table of any size: the host's card (columns, types, ranges, first rows) and
                # query_table over every row (docs/design/big-tables.md); never its rows in the prompt.
                # At most CARD_WAIT_S: past it the stored first lines go, and query_table finds the
                # copy the host goes on preparing.
                first = name not in cards
                if first:
                    cards[name] = await asyncio.to_thread(HOST_TABLE or _card, record["path"], name)
                card = cards[name]
                if isinstance(card, dict) and card.get("ok") and card.get("card_text"):
                    group[index] = {"type": "text", "name": name, "content": card["card_text"], "context": "full",
                                    FILE_ID_KEY: item.get("id")}
                    if first:
                        found["cards"] = found.get("cards", 0) + 1
                        found.setdefault("card_texts", []).append(card["card_text"])
                    continue
                if isinstance(card, dict) and card.get("ok") is False:
                    # The host could not prepare it: the person reads why, and no figure is given.
                    reason = str(card.get("detail") or card.get("reason") or say("motivo sconosciuto"))[:300]
                    print(f"[earendel] table not prepared: {card.get('reason')}: {reason}", file=sys.stderr, flush=True)
                    group[index] = {"type": "text", "name": name, "content": f"{say(UNPREPARED_LINE)}: {reason}", "context": "full",
                                    FILE_ID_KEY: item.get("id")}
                    if first:
                        found.setdefault("unprepared", []).append(reason)
                    continue
            if earendel_tabular is not None and isinstance(original, str) and earendel_tabular.delimiter(original):
                if item.get("id") not in seen:
                    seen[item.get("id")] = earendel_tabular.figures(original)
                    if seen[item.get("id")] and tables is not None:
                        tables.append(seen[item.get("id")])
                # Its own text, never Open WebUI's: it stores a CSV as "column: value" lines, two to
                # three times longer (live final27j: 3,300 prompt tokens before the first word), and
                # whole (live final28f: 361,605 characters, 177,615 tokens). A small table whole; a
                # larger one its first rows, with the exact figures and search_document for the rest.
                # Full context: Open WebUI asks the model for search queries unless every file is.
                text = original if small else earendel_tabular.sample(original, TABLE_SAMPLE_CHARS)
                text = text.encode("utf-8")[:share].decode("utf-8", "ignore")
                group[index] = {"type": "text", "name": item.get("name") or "tabella", "content": text, "context": "full",
                                FILE_ID_KEY: item.get("id")}
                continue
            # Open WebUI stores the text before it indexes it (live final27y: 47 s to 14 minutes for
            # a 118.5 KB text), and a text that fits needs no index: whole whatever the status.
            fits = content is not None and fits_whole(content, model, count)
            if content is None or fits_prompt(content, model, count) \
                    or (fits and (len(content) <= WHOLE_FILE_CHARS or whole or record.get("status") == "failed")):
                item["context"] = "full"
                if deferred_sizes is not None and content is not None:
                    deferred_sizes[file_id] = estimate_text(content)
            elif record.get("status") == "completed":
                item.pop("context", None)
                found["partial"] = True
            else:
                name = item.get("name") or "documento"
                piece = content[:FIRST_PAGES_CHARS].encode("utf-8")[:share].decode("utf-8", "ignore")
                group[index] = {"type": "text", "name": name, "content": piece}
                if record.get("status") == "failed":
                    found["partial"] = True
                else:
                    found["reading"] = True
        # Open WebUI adds top-level text after the filter. A copy in a message is
        # already charged by estimate_messages; a top-level-only piece needs its own charge.
        if deferred_sizes is not None:
            texts = [group[index] for group, index in positions if group[index].get("type") == "text"]
            message_groups = [m["files"] for m in body.get("messages", []) if isinstance(m, dict) and isinstance(m.get("files"), list)]
            if texts and not any(group is items for group, _ in positions for items in message_groups):
                deferred_sizes[file_id] = max(estimate_text(item.get("content")) for item in texts)
    return found


def answer_note(found):
    """The system note for an answer from part of a document; fixed words, never a file's name (a name
    is the uploader's text, and it would reach the system message)."""
    line = READING_LINE if found.get("reading") else PARTIAL_LINE if found.get("partial") else None
    if line is None:
        return None
    return say(PARTIAL_NOTE).format(line=say(line))


# A label from the table (a column, a value) reaches the system message only when it is a short plain
# word or phrase: it is the uploader's text (security review of the file name, 79753532).
PLAIN_LABEL = re.compile(r"^[\w .,'’/€%()+-]{1,40}$")
FIGURES_CHARS = 4000


def _label(text, fallback):
    return text if isinstance(text, str) and PLAIN_LABEL.match(text) else fallback


def figures_note(tables):
    """The system note with the exact figures of each attached table (earendel_tabular.figures);
    live final27f/g: two models gave wrong yearly totals of a CSV as computed from the file."""
    if not tables:
        return None
    lines = ["<earendel>Exact figures computed by Earendel from the attached tables. For any total, sum or count "
             "over a table use these numbers as they are: answer from them directly, without calling "
             "search_document, and do not add up rows yourself; quote each figure exactly as listed, never as "
             "more or less than it. For a total not listed here (rows over a number, before a date, with a "
             "value), call search_document once per total with the numeric column's name as text and `where` "
             "holding the conditions, and answer from its exact totals. For an average, a monthly figure or any "
             "other figure not listed here, call query_table with a SELECT over every row and answer from its result."]
    for number, table in enumerate(tables, 1):
        names = {c: _label(c, f"column {i}") for i, c in enumerate(table["columns"], 1)}
        def amounts(sums):
            return ", ".join(f"{names[c]} {v['sum']}" for c, v in sums.items())
        head = [f"Table {number} ({table['rows']} rows; columns: {', '.join(names.values())})",
                f"- all rows: {amounts(table['totals'])} ({table['rows']} rows)"]
        parts = []
        for group in table["groups"]:
            by = " and ".join(f"year of {names[c]}" if kind == "year" else names[c] for c, kind in group["by"])
            items = "; ".join(f"{' '.join(_label(k, f'value {i}') for k in value['key'])}: {amounts(value['totals'])} "
                              f"({value['rows']} rows)" for i, value in enumerate(group["values"], 1))
            parts.append(f"- by {by}: {items}")
        block = head + parts
        while len("\n".join(lines + block)) > FIGURES_CHARS and len(block) > len(head):
            block.pop()
        lines += block
    return "\n".join(lines) + "</earendel>"


def remind_last_user(body, text):
    """`text` at the end of the last user message (a plain string or the last text part)."""
    messages = body.get("messages")
    last = next((m for m in reversed(messages or []) if isinstance(m, dict) and m.get("role") == "user"), None)
    if last is None:
        return
    content = last.get("content")
    if isinstance(content, str):
        if text not in content:
            last["content"] = content + text
    elif isinstance(content, list):
        parts = [p for p in content if isinstance(p, dict) and p.get("type") == "text"]
        if parts and text not in parts[-1].get("text", ""):
            parts[-1]["text"] = parts[-1].get("text", "") + text


# Build 22 (b22c-H_m1-pycsv-segue): a follow-up answered in the chat imitated the job's progress view
# that an earlier answer of the chat carried (plan, «Ha modificato 1 file», tool steps with diffs and
# a command's traceback): no tool ran, the person's file did not change, and the answer said it had.
JOB_VIEW = re.compile(
    r'<details\b[^>]*\btype="tool_calls"[^>]*>.*?</details>'
    r'|<details>\s*<summary>(?:Piano|Plan)\b.*?</details>'
    r'|^(?:Ha |Legge |Modifica |Esegue |Has |Read |Changed |Ran )[^\n]*\u00b7 \d+(?::\d+)?(?: s| min)?$',
    re.S | re.M)
NO_TOOLS_NOTE = ("[In questa chat non hai strumenti che modificano o eseguono file. Non scrivere passi, piani, "
                 "diff o risultati di comandi, e non dire di aver modificato, creato o eseguito qualcosa. Se la persona "
                 "chiede di cambiare il programma, dille in una frase che non è stato cambiato e che può chiederlo di "
                 "nuovo; non promettere di farlo.]")


def drop_job_views(body):
    """The earlier answers without the job's progress view (steps, plan, the summary line): the chat
    model reads what was said, not a format to copy. True when one was taken out."""
    dropped = False
    for m in body.get("messages") or []:
        if not isinstance(m, dict) or m.get("role") != "assistant" or not isinstance(m.get("content"), str):
            continue
        text = JOB_VIEW.sub("", m["content"])
        if text != m["content"]:
            m["content"] = re.sub(r"\n{3,}", "\n\n", text).strip()
            dropped = True
    return dropped


def add_system_note(body, note):
    """`note` at the end of the first system message (one at the top when there is none): the chat
    templates refuse a system message anywhere but first."""
    messages = body.get("messages")
    if not isinstance(messages, list):
        return
    if messages and isinstance(messages[0], dict) and messages[0].get("role") == "system" and isinstance(messages[0].get("content"), str):
        messages[0]["content"] = f"{messages[0]['content']}\n{note}"
    else:
        messages.insert(0, {"role": "system", "content": note})


# Arc's instructions; pin-chat-models writes FILE_SYSTEM here, and FILE_SYSTEM_EN (the same rules in
# English, chat_context::ARC_SYSTEM_EN) in ARC_SYSTEM_EN: the filter picks one by Earendel's language.
ARC_SYSTEM = ""
ARC_SYSTEM_EN = ""
DAYS = ("lunedì", "martedì", "mercoledì", "giovedì", "venerdì", "sabato", "domenica")
MONTHS = ("gennaio", "febbraio", "marzo", "aprile", "maggio", "giugno", "luglio", "agosto",
          "settembre", "ottobre", "novembre", "dicembre")
DAYS_EN = ("Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday")
MONTHS_EN = ("January", "February", "March", "April", "May", "June", "July", "August", "September",
             "October", "November", "December")


# Impostazioni › Chat (host/crates/host/src/arc_settings.rs writes the file's path here): the
# personality and the time zone. The same lines as the host's PERSONALITIES. A personality is one
# concrete, checkable instruction at the end of the person's turn ([remind_personality]): a «Tono: …»
# line in the system head changed nothing (live final28p: 80, 83 and 82 words, the same text).
ARC_SETTINGS_ENV = "EARENDEL_ARC_SETTINGS"
PERSONALITIES = {
    "concisa": "Personalità scelta dalla persona: concisa. Rispondi con al massimo 40 parole in tutto, senza introduzione, elenchi né riepilogo: solo la risposta.",
    "calorosa": "Personalità scelta dalla persona: calorosa. Apri con una frase di incoraggiamento rivolta alla persona, resta preciso e chiudi offrendo un aiuto in più.",
    "didattica": "Personalità scelta dalla persona: didattica. Spiega in passi numerati, ognuno con il suo perché, e chiudi con un esempio concreto.",
    "tecnica": "Personalità scelta dalla persona: tecnica. Usa i termini tecnici esatti e i nomi propri delle cose, senza analogie né frasi di cortesia.",
}
# The same lines when Earendel is in English (the host's PERSONALITIES_EN).
PERSONALITIES_EN = {
    "concisa": "Personality the person chose: concise. Answer in at most 40 words in all, with no introduction, lists or summary: only the answer.",
    "calorosa": "Personality the person chose: warm. Open with a sentence of encouragement addressed to the person, stay precise and close by offering further help.",
    "didattica": "Personality the person chose: teaching. Explain in numbered steps, each with its reason, and close with a concrete example.",
    "tecnica": "Personality the person chose: technical. Use the exact technical terms and the proper names of things, without analogies or courtesy phrases.",
}


def arc_choices():
    """The person's choices in arc-settings.json, {} without the file or with a damaged one."""
    path = os.environ.get(ARC_SETTINGS_ENV)
    if not path:
        return {}
    try:
        with open(path, encoding="utf-8") as handle:
            saved = json.load(handle)
    except (OSError, ValueError):
        return {}
    return saved if isinstance(saved, dict) else {}


def personality_line(choices=None):
    """The personality the person chose, "" for Arc as it is."""
    choices = arc_choices() if choices is None else choices
    lines = PERSONALITIES_EN if app_language() == "en" else PERSONALITIES
    return lines.get(choices.get("personality"), "")


def remind_personality(body, choices=None):
    """The chosen personality closes the person's turn, the last thing the model reads."""
    line = personality_line(choices)
    if line:
        remind_last_user(body, f"\n\n[Earendel: {line}]")


# Earendel's language (Impostazioni › Generale, docs/i18n.md): the app writes "it" or "en" to the file
# `language` in the support folder, beside arc-settings.json. ARC_SYSTEM already answers in the
# message's language; in English this one line settles the messages that do not show one.
LANGUAGE_LINES = {"en": "If the language of the request is not clear, answer in English."}


def app_language(path=None):
    """Earendel's language, "en" or "it": EARENDEL_LANGUAGE, else the app's file; Italian without
    either (as the host's earendel_i18n)."""
    forced = os.environ.get("EARENDEL_LANGUAGE", "").strip()
    if forced in ("en", "it"):
        return forced
    if path is None:
        settings = os.environ.get(ARC_SETTINGS_ENV)
        if not settings:
            return "it"
        path = os.path.join(os.path.dirname(settings), "language")
    try:
        with open(path, encoding="utf-8") as handle:
            language = handle.read(16).strip()
    except OSError:
        return "it"
    return language if language in ("en", "it") else "it"


def language_line(path=None):
    """The answer-language line for Earendel's language, "" in Italian or without the file."""
    return LANGUAGE_LINES.get(app_language(path), "")


# The language of the person's message, by its common words: English or Italian, None when it shows
# neither (a number, a name, another language). Live test 2026-11-29 (A2): an English question was answered
# in Italian by the Light model under Arc's Italian instructions, date and Memoria block; the last words of
# the turn are what a small model follows (the personality's lesson, final28p).
# Only words distinctive to each language: «a», «in», «me», «come», «dove» are Italian too, and «la», «un»,
# «con», «del», «non», «il» Spanish or French.
ENGLISH_WORDS = frozenset(
    "the an is are was were be what how why which who whom when where there this that these those it its "
    "and or of to on for with from by about at can could would should will do does did please give "
    "write tell my you your we our they many much calculate explain make".split())
ITALIAN_WORDS = frozenset(
    "gli è sono era che quale quali chi quando questo questa questi della dei delle dal nel nella "
    "ti ci puoi potresti dammi scrivi dimmi spiega quanti quante quanto anche più ho hai perché oggi "
    "molto sempre già".split())
LANGUAGE_REMINDERS = {"en": "\n\n[Earendel: answer in English.]", "it": "\n\n[Earendel: rispondi in italiano.]"}


def message_language(text):
    """"en" or "it" when the message's own words show it, else None."""
    words = re.findall(r"[a-zàèéìòù']+", (text or "").lower().replace("’", "'"))
    en = sum(w in ENGLISH_WORDS for w in words)
    it = sum(w in ITALIAN_WORDS for w in words)
    if max(en, it) < 2 or max(en, it) <= 2 * min(en, it):
        return None
    return "en" if en > it else "it"


def remind_language(body):
    """The language of the person's last message closes their turn; nothing when it shows none (the
    system head's line keeps the app's language for those)."""
    messages = body.get("messages") if isinstance(body, dict) else None
    last = next((m for m in reversed(messages or []) if isinstance(m, dict) and m.get("role") == "user"), None)
    if last is None:
        return
    language = message_language(_text_of(last.get("content")))
    if language:
        remind_last_user(body, LANGUAGE_REMINDERS[language])


# The fixed lines this filter adds to an answer or shows the person (status lines, notes, errors), keyed
# by their Italian (live test 2026-11-29: «Ho cercato in rete.» in the English app). English first.
ENGLISH = {
    "Questa richiesta supera il contesto disponibile. La conversazione originale "
    "è conservata: apri una nuova chat con i passaggi necessari oppure allega il "
    "testo come documento. Non ho eliminato parti della domanda per rispondere.":
        "This request is longer than the context available. The conversation is kept: open a new chat with "
        "the steps you need, or attach the text as a document. I did not cut parts of the question to answer.",
    "Questo progetto richiede il controller locale Earendel aggiornato. Avvia la richiesta nella app Earendel; "
    "questa WebUI diretta non può creare, compilare o avviare il progetto. Nessun artefatto è stato creato.":
        "This project needs Earendel's local controller, up to date. Start the request in the Earendel app; "
        "this direct WebUI cannot create, build or run the project. Nothing was created.",
    "Sto ancora leggendo il documento: rispondo dalle prime pagine.":
        "I am still reading the document: I answer from its first pages.",
    "Ho letto solo le parti pertinenti del documento.": "I read only the relevant parts of the document.",
    "Non riesco a preparare la tabella": "I cannot prepare the table",
    "Ricordo in attesa di conferma nella pagina Memoria.": "Memory waiting for your confirmation in the Memory page.",
    "L'ho proposto: confermalo nella pagina Memoria.": "I proposed it: confirm it in the Memory page.",
    "Per esportare il testo esatto, usa un solo blocco ```text con 1–4096 byte UTF-8 "
    "e un nome come nota.txt (lettere, numeri, trattino o underscore).":
        "To export the exact text, use a single ```text block of 1–4096 UTF-8 bytes and a name like "
        "note.txt (letters, digits, hyphen or underscore).",
    "Esportazione TXT esatta non disponibile: verifica accesso, modello locale e strumenti Earendel aggiornati.":
        "Exact TXT export is not available: check access, the local model and that Earendel's tools are up to date.",
    "Per creare il prototipo usa: Crea un prototipo frontend chiamato nome.html "
    "con questo brief:, seguito da un solo blocco ```text di 1–4096 byte UTF-8.":
        "To create the prototype write: Create a frontend prototype called name.html with this brief:, "
        "followed by a single ```text block of 1–4096 UTF-8 bytes.",
    "Prototipo frontend non disponibile: verifica modello locale e strumenti Earendel aggiornati.":
        "Frontend prototype not available: check the local model and that Earendel's tools are up to date.",
    "motivo sconosciuto": "unknown reason",
    # Older profile files contained only the heading and the person's original words.
    "Cosa la persona ha chiesto di ricordare di sé (Memoria, scritto da lei):":
        "What the person asked to remember about themselves (Memory, written by them):",
    "Cosa la persona ha chiesto di ricordare di sé (Memoria, scritto da lei). Serve a risponderle: non scrivere "
    "il suo nome né questi dati in titoli, testi, file o firme, se la richiesta non lo chiede:":
        "What the person asked to remember about themselves (Memory, written by them). It is for answering them: "
        "do not write their name or these details in titles, texts, files or signatures, unless the request asks for it:",
    "Cosa la persona ha chiesto di ricordare di sé (Memoria, scritto da lei). Usali in un testo o file solo se la "
    "richiesta chiede i suoi dati («la mia fattura», «una lettera da parte mia»); se non nomina nessuno, scrivi un "
    "segnaposto come «Il tuo nome»:":
        "What the person asked to remember about themselves (Memory, written by them). Put them in a text or file only "
        "when the request asks for the person's own details (\"my invoice\", \"a letter from me\"); where it names no one, "
        "write a placeholder such as \"Your name\":",
    # What the model is told (2026-11-29: Italian notes and reminders reached the model in the English app).
    OPEN_REMINDER: " [For an open question: one query for every figure you will cite, grouped as the sentence "
                   "presents it (a total per client: GROUP BY client; a single invoice: say so), and the row's currency.]",
    TABLE_REMINDER: "\n\n[Earendel: the rows of the attached table are not here. For every figure call query_table "
                    "with a SELECT and answer only from its result; if there is a currency column, filter or group by currency.]",
    UNPREPARED_NOTE: "<earendel>An attached table could not be prepared. Begin the answer with exactly this sentence, "
                     "with the reason given in the attachment: «{line}: <reason>». Give no figure from it.</earendel>",
    PARTIAL_NOTE: "<earendel>Only part of an attached document is in front of you. Begin the answer with exactly this "
                  "sentence: «{line}»</earendel>",
    NO_TOOLS_NOTE: "[In this chat you have no tools that change or run files. Do not write steps, plans, diffs or "
                   "command results, and do not say you changed, created or ran something. If the person asks to "
                   "change the program, say in one sentence that it was not changed and that they can ask again; "
                   "do not promise to do it.]",
    "Crea il file TXT esatto già acquisito da questo turno. Chiama write_file senza argomenti; nome e contenuto sono già validati.":
        "Create the exact TXT file already acquired in this turn. Call write_file with no arguments; name and content are already validated.",
}
EXACT_TXT_TURN = "Crea il file TXT esatto già acquisito da questo turno. Chiama write_file senza argomenti; nome e contenuto sono già validati."


def say(text):
    """`text` in Earendel's language: its English in English, the Italian as given otherwise."""
    return ENGLISH.get(text, text) if app_language() == "en" else text


def chosen_zone(choices=None):
    """The zone the person chose, None for the Mac's (or a zone this Mac does not know)."""
    choices = arc_choices() if choices is None else choices
    zone = choices.get("time_zone")
    if not isinstance(zone, str) or not zone or ".." in zone or len(zone) > 64:
        return None
    try:
        from zoneinfo import ZoneInfo
        ZoneInfo(zone)
    except Exception:
        return None
    return zone


def local_zone():
    """The Mac's time zone name, from /etc/localtime; Europe/Rome when it cannot be read."""
    try:
        path = os.path.realpath("/etc/localtime")
    except OSError:
        path = ""
    return path.split("/zoneinfo/", 1)[1] if "/zoneinfo/" in path else "Europe/Rome"


def today_line(now=None, zone=None):
    """Today's date for the model. No time: the line would change the prompt every minute."""
    zone = zone or chosen_zone() or local_zone()
    if now is None:
        try:
            from zoneinfo import ZoneInfo
            now = datetime.now(ZoneInfo(zone))
        except Exception:
            now = datetime.now()
    # The coming days with their weekday (live final28k: «scade lunedì 3 novembre», a Tuesday).
    if app_language() == "en":
        coming = ", ".join(f"{DAYS_EN[(now + timedelta(days=d)).weekday()]} {(now + timedelta(days=d)).day}" for d in range(1, 8))
        return (f"Today is {DAYS_EN[now.weekday()]} {now.day} {MONTHS_EN[now.month - 1]} {now.year}, "
                f"time zone {zone}. Coming days: {coming}. For the exact time call get_current_timestamp.")
    coming = ", ".join(f"{DAYS[(now + timedelta(days=d)).weekday()]} {(now + timedelta(days=d)).day}" for d in range(1, 8))
    return (f"Oggi è {DAYS[now.weekday()]} {now.day} {MONTHS[now.month - 1]} {now.year}, "
            f"fuso orario {zone}. Prossimi giorni: {coming}. Per l'ora esatta chiama get_current_timestamp.")


# The heading personal_memory.rs wrote from 2026-11-25 (CHAT_HEAD, CHAT_HEAD_EN) and the one it writes now.
CURRENT_PERSON_HEAD = {
    "Cosa la persona ha chiesto di ricordare di sé (Memoria, scritto da lei). Serve a risponderle: non scrivere il suo "
    "nome né questi dati in titoli, testi, file o firme, se la richiesta non lo chiede:":
        "Cosa la persona ha chiesto di ricordare di sé (Memoria, scritto da lei). Usali in un testo o file solo se la "
        "richiesta chiede i suoi dati («la mia fattura», «una lettera da parte mia»); se non nomina nessuno, scrivi un "
        "segnaposto come «Il tuo nome»:",
    "What the person asked to remember about themselves (Memory, written by them). It is for answering them: do not "
    "write their name or these details in titles, texts, files or signatures, unless the request asks for it:":
        "What the person asked to remember about themselves (Memory, written by them). Put them in a text or file only "
        "when the request asks for the person's own details (\"my invoice\", \"a letter from me\"); where it names no one, "
        "write a placeholder such as \"Your name\":",
}


# Memoria (host/crates/host/src/personal_memory.rs): the profile the host saved, at most this long.
PERSON_MAX_CHARS = 2000


# The models Earendel runs on this Mac (and its vision model): anything else needs the cloud switch.
LOCAL_MODELS = frozenset(MODEL_NUM_CTX) | {"qwen3-vl:8b"}


def person_line(user=None, model=None):
    """This user's saved profile ("" without one): the host writes it, already capped and made only of
    what the person confirmed, into <folder>/<first 24 hex of sha256(user id)>.json in the folder the
    chat's environment names. A model outside this Mac gets it only with the person's cloud switch."""
    folder = os.environ.get("EARENDEL_PERSONAL_MEMORY")
    if not folder or not isinstance(user, str) or not user:
        return ""
    path = os.path.join(folder, hashlib.sha256(user.encode("utf-8")).hexdigest()[:24] + ".json")
    try:
        with open(path, encoding="utf-8") as handle:
            saved = json.load(handle)
    except (OSError, ValueError):
        return ""
    if not isinstance(saved, dict) or not (model in LOCAL_MODELS or saved.get("cloud") is True):
        return ""
    # The host writes the profile in both languages (personal_memory.rs `prompt`, `prompt_en`); a file
    # an older host wrote has only the Italian one.
    prompt = saved.get("prompt")
    if app_language() == "en":
        translated = saved.get("prompt_en")
        if isinstance(translated, str) and translated:
            prompt = translated
        elif isinstance(prompt, str):
            heading, newline, entries = prompt.partition("\n")
            prompt = say(heading) + newline + entries
    if isinstance(prompt, str):
        # The host writes the heading when the profile is saved: one saved before the placeholder rule
        # (acceptance 2026-11-30, case 2) is read with the current heading.
        heading, newline, entries = prompt.partition("\n")
        prompt = CURRENT_PERSON_HEAD.get(heading, heading) + newline + entries
    return prompt[:PERSON_MAX_CHARS] if isinstance(prompt, str) else ""


# Shown under the answer when the message only proposed a memory (live test final17: the chat said
# "Ho memorizzato" for a proposal still to confirm).
PENDING_MEMORY_LINE = "Ricordo in attesa di conferma nella pagina Memoria."
PENDING_MEMORY_MAX_AGE_S = 600


# Sentences that say a memory was kept, which a proposal is not (final22: "Ho aggiunto alla memoria"
# above the fixed line). Each is replaced by what happened.
SAVED_CLAIM = re.compile(
    r"[^.!?\n]*\b(?:ho\s+(?:aggiunto|salvato|memorizzato|registrato|annotato|ricordato)|l'ho\s+(?:aggiunto|salvato|memorizzato|registrato|annotato)"
    r"|(?:me\s+lo\s+|lo\s+)?ricorderò|terrò\s+a\s+mente|è\s+stato\s+(?:aggiunto|salvato|memorizzato)"
    r"|i(?:'ve| have)\s+(?:added|saved|stored|noted|remembered)|i'll\s+remember|i\s+will\s+remember)\b[^.!?\n]*[.!?]?",
    re.IGNORECASE)
PROPOSED_SENTENCE = "L'ho proposto: confermalo nella pagina Memoria."


def without_saved_claims(text):
    """`text` with every sentence claiming a memory was kept replaced, once, by PROPOSED_SENTENCE."""
    if not isinstance(text, str) or not SAVED_CLAIM.search(text):
        return text
    first = [True]

    def swap(match):
        found = match.group(0)
        lead = found[:len(found) - len(found.lstrip())]
        if first[0]:
            first[0] = False
            return lead + say(PROPOSED_SENTENCE)
        return ""
    return re.sub(r"[ \t]{2,}", " ", SAVED_CLAIM.sub(swap, text)).strip()


def _person_file(user):
    folder = os.environ.get("EARENDEL_PERSONAL_MEMORY")
    if not folder or not isinstance(user, str) or not user:
        return None
    return os.path.join(folder, hashlib.sha256(user.encode("utf-8")).hexdigest()[:24] + ".json")


def chat_memory_enabled(user, chat):
    path = _person_file(user)
    if not path or not isinstance(chat, str) or not chat:
        return True
    marker = os.path.join(os.path.dirname(path), "chat-opt-outs", hashlib.sha256(chat.encode()).hexdigest()[:24], os.path.basename(path))
    try:
        os.stat(marker)
    except FileNotFoundError:
        return True
    except OSError:
        return False
    return False


def pending_memory(user, question, now=None):
    """True when the host just saved a proposal from this message: an unconfirmed entry, added in the
    last ten minutes, whose text is in the question. The host decides what a proposal is
    (personal_memory.rs); this only reads what it wrote."""
    path = _person_file(user)
    if not path or not isinstance(question, str) or not question:
        return False
    try:
        with open(path, encoding="utf-8") as handle:
            saved = json.load(handle)
    except (OSError, ValueError):
        return False
    now = time.time() if now is None else now
    said = " ".join(question.lower().split())
    for entry in saved.get("entries", []) if isinstance(saved, dict) else []:
        if not isinstance(entry, dict) or entry.get("confirmed") is not False:
            continue
        text = " ".join(str(entry.get("text") or "").lower().split())
        added = entry.get("added_at")
        if text and text in said and isinstance(added, (int, float)) and now - added <= PENDING_MEMORY_MAX_AGE_S:
            return True
    return False


def connector_notes(question, path=None):
    """What to do about each connector the question names that the chat cannot use yet ([] for none):
    the host writes, for every connector not connected, the words that name it and one sentence
    (connectors.rs, chat_state). Final22: with GitHub off, a question about a repository went to the
    web search and nobody said a connector existed."""
    path = path or os.environ.get("EARENDEL_CONNECTORS_STATE")
    if not path or not isinstance(question, str) or not question:
        return []
    try:
        with open(path, encoding="utf-8") as handle:
            state = json.load(handle)
    except (OSError, ValueError):
        return []
    said = set(re.findall(r"[^\W_]+", question.lower()))
    notes = []
    # The host writes each sentence in both languages (`how`, `how_en`); a file an older host wrote has `how`.
    english = app_language() == "en"
    for row in state.get("connectors", []) if isinstance(state, dict) else []:
        if not isinstance(row, dict) or not isinstance(row.get("how"), str):
            continue
        how = row["how_en"] if english and isinstance(row.get("how_en"), str) and row["how_en"] else row["how"]
        named = [w for w in row.get("words", []) if isinstance(w, str)]
        if any(w in said for w in named) and how not in notes:
            notes.append(how)
    return notes


# The first sentence of ARC_SYSTEM, and the provider of each cloud family (`cloud/<family>/<model>`).
ON_THE_MAC = "Sei Arc su questo Mac."
ON_THE_MAC_EN = "You are Arc on this Mac."
CLOUD_PROVIDERS = {"anthropic": "Anthropic", "openai": "OpenAI", "xai": "xAI", "chatgpt": "OpenAI (piano ChatGPT)"}
CLOUD_PROVIDERS_EN = {**CLOUD_PROVIDERS, "chatgpt": "OpenAI (ChatGPT plan)"}


def identity(system, model, record=None):
    """ARC_SYSTEM with a true first sentence: with a cloud model it names the model and its provider
    (live final27: Grok answered «Sono Arc, non Grok.» to an Arc said to run on this Mac). The label is
    the selector's own («Grok 4.7 · xAI · esce dal Mac»), else the model's id."""
    english = system.startswith(ON_THE_MAC_EN)
    opening = ON_THE_MAC_EN if english else ON_THE_MAC
    if not isinstance(model, str) or not model.startswith("cloud/") or not system.startswith(opening):
        return system
    parts = model.split("/", 2)
    family, slug = (parts[1], parts[2]) if len(parts) == 3 else ("", model)
    name = record.get("name") if isinstance(record, dict) else None
    label = name.split(" \u00b7 ")[0].strip() if isinstance(name, str) and name.strip() else slug
    if english:
        provider = CLOUD_PROVIDERS_EN.get(family, family)
        said = f"You are Arc, using {label} by {provider} in this chat." if provider else f"You are Arc, using {label} in this chat."
        return said + system[len(ON_THE_MAC_EN):]
    provider = CLOUD_PROVIDERS.get(family, family)
    said = f"Sei Arc, che in questa chat usa {label} di {provider}." if provider else f"Sei Arc, che in questa chat usa {label}."
    return said + system[len(ON_THE_MAC):]


def arc_system(body, now=None, zone=None, user=None, model_record=None):
    """Arc's instructions and today's date, first in the request's own system message.

    Open WebUI sends the call after a tool result with bypass_system_prompt: a system prompt kept on
    the model was missing from it, so the two calls of one turn differed before the document and the
    engine read the document again (live 2026-10-30, 16K tokens, 25 s). In the request they reach
    both calls. The line changes once a day; the person's Memoria profile follows it.
    """
    messages = body.get("messages")
    if not isinstance(messages, list):
        return False
    system = ARC_SYSTEM_EN if app_language() == "en" and ARC_SYSTEM_EN else ARC_SYSTEM
    use_memory = body.pop("earendel_personal_memory", True) is not False
    profile = person_line(user, body.get("model")) if use_memory else ""
    head = "\n".join(part for part in (identity(system, body.get("model"), model_record), language_line(), today_line(now, zone), profile) if part)
    first = messages[0] if messages else None
    if isinstance(first, dict) and first.get("role") == "system":
        content = first.get("content")
        if not isinstance(content, str) or content.startswith(head):
            return False
        first["content"] = f"{head}\n\n{content}" if content else head
    else:
        messages.insert(0, {"role": "system", "content": head})
    return True


# Founder, 2026-11-29: Earendel no longer caps how much a model thinks («every model must have the
# maximum tokens it can support, we stop deciding»). Removed here: the 1,536-token ceiling on every chat
# turn that thinks (final7: a date question thought 6,024 tokens and expired at 120 s; now the turn's
# limit counts silence, and reasoning that streams is not silence: reasoning.rs `extend`), the
# composer's 128/384/768/1,536 levels, and the 128-token cap on a follow-up over a read document
# (LEARNINGS 2026-10-30: 27-78 s to the first word without it). What stays is the person's choice.
#
# The composer's menu (loader.js) sends, through the host (completion.rs, THINKING_KEY): "spento" (no
# thinking for this turn), "acceso" (the person wants it to reason), "effort:<value>" (a named effort
# of the model, sent to the engine as `think`, which passes it only to a template that reads it), or
# for Automatico the host's own choice per message (an old level name: reason as decided).
THINKING_KEY = "earendel_thinking"
THINKING_OFF = "spento"
THINKING_ON = "acceso"
EFFORT_PREFIX = "effort:"
EFFORT_VALUE = re.compile(r"^[a-z0-9][a-z0-9._-]{0,15}$")


def apply_chat_thinking(body):
    """The chat's reasoning choice for this turn, with no cap on how far it thinks.

    "spento" turns thinking off; "acceso" turns it on; "effort:<value>" turns it on with that named
    effort. Anything else (Automatico: the host decided per message) leaves `think` as it is. A cap a
    caller already set in the options is removed: no limit of ours reaches the engine.
    """
    level = body.pop(THINKING_KEY, None)
    options = body.get("options")
    if not isinstance(options, dict):
        return False
    options.pop("thinking_budget_tokens", None)
    options.pop("reasoning_budget_message", None)
    if level == THINKING_OFF:
        body["think"] = options["think"] = False
        return True
    if level == THINKING_ON:
        body["think"] = options["think"] = True
        return True
    effort = level[len(EFFORT_PREFIX):] if isinstance(level, str) and level.startswith(EFFORT_PREFIX) else None
    if effort is not None and EFFORT_VALUE.match(effort):
        body["think"] = options["think"] = effort
        return True
    return False


def answer_documents_directly(body):
    """Thinking follows the request. A file stays full context either way.

    A lookup in an attached file does not open a trace. A summary or a
    comparison does. The choice is not "every document" and not the model name.
    """
    apply_request(body)


def has_model_preflight(name, record):
    """Only defer admission when Open WebUI selected one validating local endpoint."""
    if (not isinstance(name, str) or name.startswith("cloud/") or not isinstance(record, dict)
            or record.get("direct") or record.get("connection_type", "local") != "local"
            or record.get("id") != name or record.get("owned_by") != "ollama"):
        return False
    tag = record.get("ollama")
    return (isinstance(tag, dict) and tag.get("model") == name
            and tag.get("earendel_prompt_preflight") is True
            and isinstance(tag.get("urls"), list) and len(tag["urls"]) == 1)


def fit_messages(messages, extra_tokens=0, budget=None, *, model_preflight=False):
    budget = PROMPT_BUDGET if budget is None else budget
    if estimate_messages(messages) + extra_tokens <= budget:
        return messages, "ok"
    fitted = []
    changed = False
    for message in messages:
        if (isinstance(message, dict) and message.get("role") == "assistant"
                and isinstance(message.get("content"), str) and not message.get("tool_calls")
                and not message.get("function_call")):
            content = compact_repetitions(message["content"])
            changed = changed or content != message["content"]
            fitted.append({**message, "content": content})
        else:
            fitted.append(message)
    if not model_preflight and estimate_messages(fitted) + extra_tokens > budget:
        raise ValueError(say(TOO_LONG))
    return fitted, "ripetizioni" if changed else "ok"


async def _show(emitter, content):
    """The open window listens for this. Writing the database does not move it."""
    if emitter is None or not content:
        return
    result = emitter({"type": "chat:completion", "data": {
        "content": content,
        "output": [{"type": "message", "role": "assistant", "status": "completed",
                    "content": [{"type": "output_text", "text": content}]}],
        "done": True,
    }})
    if hasattr(result, "__await__"):
        await result


# Live test final26 (docs/measurements/2026-11-final26-web-timing.md): a web answer showed nothing
# for 95-109 s. Each search and each page read gets a fixed line the moment the model asks for it
# (the stream hook sees the call just before Open WebUI runs it). Never the query, the address or
# the page: only counts.
WEB_SEARCH, WEB_PAGE = "search_web", "fetch_url"
WEB_STATE = "earendel_web_progress"


def _turn_web_calls(body):
    """(searches, pages) the model already asked for since the person's last message."""
    messages = body.get("messages") if isinstance(body, dict) else None
    if not isinstance(messages, list):
        return 0, 0
    start = 0
    for i, message in enumerate(messages):
        if isinstance(message, dict) and message.get("role") == "user":
            start = i + 1
    searches = pages = 0
    for message in messages[start:]:
        if not isinstance(message, dict) or message.get("role") != "assistant":
            continue
        for call in message.get("tool_calls") or []:
            name = (call.get("function") or {}).get("name") if isinstance(call, dict) else None
            searches += name == WEB_SEARCH
            pages += name == WEB_PAGE
    return searches, pages


def web_line(searches, pages, name):
    english = app_language() == "en"
    if name == WEB_PAGE:
        if english:
            return "Reading 1 page…" if pages == 1 else f"Reading {pages} pages…"
        return "Leggo 1 pagina…" if pages == 1 else f"Leggo {pages} pagine…"
    if english:
        return "Searching the web…" if searches == 1 else f"Searching the web: {searches} searches…"
    return "Cerco in rete…" if searches == 1 else f"Cerco in rete: {searches} ricerche…"


def web_done_line(pages):
    if app_language() == "en":
        if not pages:
            return "Searched the web."
        return "Read 1 page." if pages == 1 else f"Read {pages} pages."
    if not pages:
        return "Ho cercato in rete."
    return "Ho letto 1 pagina." if pages == 1 else f"Ho letto {pages} pagine."


async def show_web_progress(event, body, metadata, emitter):
    """Status lines for the web calls in one streamed chunk; closes them when the answer starts."""
    if emitter is None or not isinstance(event, dict):
        return
    state = metadata if isinstance(metadata, dict) else {}
    searches, pages = _turn_web_calls(body)
    lines = []
    answering = False
    for choice in event.get("choices") or []:
        delta = choice.get("delta") if isinstance(choice, dict) else None
        if not isinstance(delta, dict):
            continue
        for call in delta.get("tool_calls") or []:
            # A streamed call names its function once, in its first piece.
            name = (call.get("function") or {}).get("name") if isinstance(call, dict) else None
            if name not in (WEB_SEARCH, WEB_PAGE):
                continue
            searches += name == WEB_SEARCH
            pages += name == WEB_PAGE
            lines.append((web_line(searches, pages, name), False))
        if isinstance(delta.get("content"), str) and delta["content"].strip():
            answering = True
    if lines:
        state[WEB_STATE] = "open"
    elif answering and state.get(WEB_STATE) == "open":
        state[WEB_STATE] = "closed"
        lines.append((web_done_line(pages), True))
    for description, done in lines:
        result = emitter({"type": "status", "data": {"description": description, "done": done}})
        if hasattr(result, "__await__"):
            await result


DEVELOPER_KEY = 'earendel_developer'
# A sentence the host writes ahead of the answer, already in the app's language (chat_agent.rs LEAD_KEY:
# a command not run because the model wrote it in a loop). The inlet keeps it in the turn's metadata;
# stream() puts it before the answer's first words, so its wording is the host's, never the model's.
LEAD_KEY = 'earendel_lead'


def take_lead(body, metadata):
    """Move the host's sentence (LEAD_KEY) from the request into the turn's metadata."""
    lead = body.pop(LEAD_KEY, None) if isinstance(body, dict) else None
    if isinstance(metadata, dict):
        metadata.pop(LEAD_KEY, None)
        if isinstance(lead, str) and lead.strip():
            metadata[LEAD_KEY] = lead.strip()


def lead_first(event, metadata):
    """Put the host's sentence before the first words of the answer, once; an answer that ends with no
    words gets the sentence alone."""
    lead = metadata.get(LEAD_KEY) if isinstance(metadata, dict) else None
    if not lead or not isinstance(event, dict):
        return
    for choice in event.get('choices') or []:
        if not isinstance(choice, dict):
            continue
        delta = choice.get('delta')
        text = delta.get('content') if isinstance(delta, dict) else None
        if isinstance(text, str) and text:
            delta['content'] = lead + '\n\n' + text
        elif choice.get('finish_reason'):
            if not isinstance(delta, dict):
                delta = choice['delta'] = {}
            delta['content'] = lead
        else:
            continue
        metadata.pop(LEAD_KEY, None)
        return


def developer_verdict(body, metadata):
    """The inlet's verdict (DEVELOPER_KEY) when it ran; the keyword rules on `body` otherwise."""
    if isinstance(metadata, dict) and DEVELOPER_KEY in metadata:
        return bool(metadata[DEVELOPER_KEY])
    return bool(developer_request(body))


def offer_workspace_recovery(body, metadata):
    """Expose the recovery call only on the provider request that follows a real refusal."""
    resolved = metadata.get("tools") or {}
    method = resolved.get("continue_in_workspace") if isinstance(resolved, dict) else None
    if not isinstance(method, dict) or method.get("tool_id") != "write_file" or not isinstance(body.get("tools"), list):
        return
    contract = metadata.get("earendel_file_contract")
    eligible = bool(metadata.get("earendel_file_route") is True and body.get("model") in LOCAL_MODELS
                    and isinstance(contract, dict) and not contract.get("skill_id")
                    and metadata.get("chat_id") and metadata.get("message_id"))
    metadata["earendel_workspace_eligible"] = eligible
    if eligible and metadata.get("earendel_workspace_requested") is True:
        for key in ("tools", "tool_choice", "functions", "function_call"):
            body.pop(key, None)
        return
    body["tools"] = [t for t in body["tools"] if not isinstance(t, dict) or (t.get("function") or {}).get("name") != "continue_in_workspace"]
    failed = metadata.get("earendel_writer_failure") or {}
    if (eligible and failed.get("refused") in ("format", "file_conflict") and failed.get("chat_id") == metadata["chat_id"]
            and failed.get("message_id") == metadata["message_id"] and isinstance(method.get("spec"), dict)):
        body["tools"].append({"type": "function", "function": method["spec"]})


def filter_attachment_tools(body, metadata):
    """Offer the writer's readers only for files attached to the resolved Open WebUI call."""
    resolved = metadata.get("tools")
    if not isinstance(resolved, dict) or not isinstance(body.get("tools"), list):
        return
    readers = {"search_document", "query_table"}
    unavailable = set(readers)
    known = metadata.get("earendel_file_readers", {})
    for item in metadata.get("files") or []:
        if not isinstance(item, dict):
            continue
        if item.get("type") == "text":
            file_id = item.get(FILE_ID_KEY)
        elif item.get("type", "file") == "file":
            file_id = item.get("id") or item.get("url")
        else:
            continue
        if isinstance(file_id, str) and file_id and not file_id.startswith(("https://", "http://", "data:")):
            # Open WebUI may attach additional files after inlet. Their tools check access at use.
            unavailable.difference_update(known.get(file_id, readers))

    def keep(tool):
        action = (tool.get("function") or {}).get("name") if isinstance(tool, dict) else None
        return action not in unavailable or (resolved.get(action) or {}).get("tool_id") != "write_file"

    body["tools"] = [tool for tool in body["tools"] if keep(tool)]


class Filter:
    async def request(self, body, __metadata__=None):
        """Narrow the resolved native schema after Open WebUI loads tools.

        Generic exports retain their path/content schema. This skill already
        owns those inputs; advertising them invites the model to rewrite data.
        The writer still revalidates any explicit arguments at execution.
        """
        metadata = __metadata__ if isinstance(__metadata__, dict) else {}
        if metadata.get('earendel_personal_memory') is False and isinstance(body.get('tools'), list):
            def memory_tool(tool):
                name = (tool.get('function') or {}).get('name', '') if isinstance(tool, dict) else ''
                return name == 'ricorda' or (name.endswith('_ricorda') and 'earendel' in name)
            body['tools'] = [tool for tool in body['tools'] if not memory_tool(tool)]
        if developer_verdict(body, metadata):
            raise ValueError(say(DEVELOPER_HOST_REQUIRED))
        offer_workspace_recovery(body, metadata)
        filter_attachment_tools(body, metadata)
        contract = metadata.get('earendel_file_contract')
        if not isinstance(contract, dict) or not contract.get('skill_id'):
            return body
        source = requested_file({'user_message': metadata.get('earendel_skill_request')})
        if (source != contract or contract.get('skill_error')
                or not metadata.get('chat_id') or not metadata.get('message_id')):
            raise ValueError(say(skill_unavailable(contract)))
        if contract['skill_id'] == FRONTEND_ID:
            # Keep the authenticated design turn at its qualified generation
            # setting, including the post-write continuation. This changes only
            # this provider request, never saved model or user preferences.
            options = body.get('options')
            body['options'] = {**(options if isinstance(options, dict) else {}), 'temperature': 0}
        written = metadata.get('earendel_frontend_written')
        if contract['skill_id'] == FRONTEND_ID and written == {
                'chat_id': metadata['chat_id'], 'message_id': metadata['message_id'],
                'skill_id': FRONTEND_ID, 'skill_version': contract['skill_version']}:
            # Set only by the authenticated writer after storage. End provider
            # tool repetition while retaining normal final persistence/proof.
            for key in ('tools', 'tool_choice', 'functions', 'function_call'):
                body.pop(key, None)
            return body
        tools = body.get('tools')
        if (not isinstance(tools, list) or len(tools) != 1
                or tools[0].get('type') != 'function'
                or tools[0].get('function', {}).get('name') != 'write_file'):
            raise ValueError(say(skill_unavailable(contract)))
        if contract['skill_id'] == FRONTEND_ID:
            body['tools'] = [{'type': 'function', 'function': {
                **tools[0]['function'], 'description': FRONTEND_INSTRUCTION_EN if app_language() == 'en' else FRONTEND_INSTRUCTION,
                'parameters': {'type': 'object', 'properties': {'content': {
                    'type': 'string', 'description': 'Complete design JSON matching the required schema; no Markdown fences.'}},
                    'required': ['content'], 'additionalProperties': False},
            }}]
            return body
        body['tools'] = [{'type': 'function', 'function': {
            **tools[0]['function'],
            'description': 'Create the one literal TXT attachment already validated for this turn. '
                           'Call write_file with no arguments; the server binds its name and exact bytes.',
            'parameters': {'type': 'object', 'properties': {}, 'additionalProperties': False},
        }}]
        return body

    async def stream(self, event, __body__=None, __metadata__=None, __event_emitter__=None):
        await show_web_progress(event, __body__ or {}, __metadata__, __event_emitter__)
        lead_first(event, __metadata__)
        # Tool arguments/results still flow. Only the module can conclude a file action. The inlet
        # judged the request on the body as sent; Open WebUI hands stream() its form_data after the
        # files step (files popped, the question wrapped in sources), where the host's route no longer
        # matches the text (live final27y: a whole answer about an attached CSV dropped).
        metadata = __metadata__ if isinstance(__metadata__, dict) else {}
        wants_file = metadata['earendel_file_contract'] if 'earendel_file_contract' in metadata \
            else requested_file(__body__ or {})
        if developer_verdict(__body__ or {}, metadata) or wants_file:
            for choice in event.get('choices') or []:
                for key in ('delta', 'message'):
                    delta = choice.get(key)
                    if isinstance(delta, dict):
                        for field in ('content', 'reasoning', 'reasoning_content'):
                            delta.pop(field, None)
        return event

    async def inlet(self, body, __user__=None, __metadata__=None, __chat_id__=None, __message_id__=None, __event_emitter__=None, __model__=None):
        # Genuine developer jobs are executed by the authenticated local host,
        # never this generic provider path. Caller metadata cannot bypass it.
        if developer_request(body):
            raise ValueError(say(DEVELOPER_HOST_REQUIRED))
        user_id = (__user__ or {}).get('id') if isinstance(__user__, dict) else None
        chat = (__metadata__ or {}).get('chat_id') or __chat_id__ or body.get('chat_id')
        if (__metadata__ or {}).get('earendel_personal_memory') is False or not chat_memory_enabled(user_id, chat):
            body['earendel_personal_memory'] = False
        take_lead(body, __metadata__)
        if isinstance(__metadata__, dict):
            __metadata__.pop('earendel_skill_request', None)
            __metadata__.pop('earendel_frontend_written', None)
            __metadata__.pop('earendel_writer_failure', None)
            __metadata__.pop('earendel_workspace_eligible', None)
            __metadata__.pop('earendel_workspace_requested', None)
            route = body.get('earendel_route')
            __metadata__['earendel_file_route'] = isinstance(route, dict) and route.get('route') == 'file'
            # Decided here, on the body as the host sent it: the later hooks see Open WebUI's rewrite
            # (the attached text wrapped around the question), where the keyword rules can read a
            # document that describes a program as a project (audit 2026-11-29: a whole answer erased).
            __metadata__[DEVELOPER_KEY] = False
            if body.get('earendel_personal_memory') is False:
                __metadata__['earendel_personal_memory'] = False
        messages = body.get("messages")
        if not isinstance(messages, list) or not messages:
            return body
        # apply_request below decides on the person's message as the host sent it: the reminders appended to
        # it here detach the host's route, bound to the text it routed (live test 2026-11-30, item 20).
        last = max((i for i, m in enumerate(messages) if isinstance(m, dict) and m.get("role") == "user"), default=None)
        sent = {**body, "messages": [copy.deepcopy(m) if i == last else m for i, m in enumerate(messages)]}
        contract = requested_file(body)
        if contract and contract.get('skill_id'):
            if contract.get('skill_error'):
                raise ValueError(say(skill_input_error(contract)))
            # Raw caller tools are snapshotted by Open WebUI before this inlet.
            # The task module strips them; direct upstream calls must fail closed.
            if 'tools' in body or 'functions' in body:
                raise ValueError(say(skill_unavailable(contract)))
            if not isinstance(__metadata__, dict) or not __metadata__.get('chat_id') or not __metadata__.get('message_id'):
                raise ValueError(say(skill_unavailable(contract)))
            for key in ('tool_servers', 'terminal_id', 'skill_ids', 'tools', 'files'):
                __metadata__.pop(key, None)
        if isinstance(__metadata__, dict):
            __metadata__['earendel_file_contract'] = contract
        if drop_job_views(body):
            add_system_note(body, say(NO_TOOLS_NOTE))
        question = next((_text_of(m.get("content")) for m in reversed(messages) if isinstance(m, dict) and m.get("role") == "user"), "")
        tables = []
        deferred_sizes = {}
        readers = {}
        found = await choose_file_context(body, question=question, tables=tables, user=__user__,
                                          deferred_sizes=deferred_sizes, readers=readers)
        if isinstance(__metadata__, dict):
            __metadata__["earendel_file_readers"] = readers
        arc_system(body, user=(__user__ or {}).get("id") if isinstance(__user__, dict) else None, model_record=__model__)
        remind_personality(body)
        if not (contract and contract.get('skill_id')):
            # An exact-file skill re-reads the turn as written; the table reminder, when there is one, stays last.
            remind_language(body)
        figures = figures_note(tables)
        if figures:
            add_system_note(body, figures)
        if found.get("cards"):
            add_system_note(body, QUERY_NOTE)
            remind_last_user(body, say(TABLE_REMINDER) + (say(OPEN_REMINDER) if OPEN_QUESTION.search(question or "") else ""))
        if found.get("unprepared"):
            add_system_note(body, say(UNPREPARED_NOTE).format(line=say(UNPREPARED_LINE)))
        if earendel_tabular is not None:
            # The outlet keeps this turn's answer to figures from queries, the card or the exact figures.
            chat_id = (__metadata__ or {}).get("chat_id") if isinstance(__metadata__, dict) else None
            chat_id = chat_id or __chat_id__ or body.get("chat_id")
            earendel_tabular.table_turn(chat_id, bool(found.get("cards") or tables or found.get("unprepared")))
            for text in found.get("card_texts", []) + ([figures] if figures else []):
                earendel_tabular.remember_figures(chat_id, text)
        if any(isinstance(item, dict) and item.get("type") in ("file", "text") for group in file_groups(body) for item in group):
            add_system_note(body, ATTACHED_NOTE)
        note = answer_note(found)
        if note:
            add_system_note(body, note)
            if __event_emitter__ is not None:
                line = say(READING_LINE if found["reading"] else PARTIAL_LINE)
                await __event_emitter__({"type": "status", "data": {"description": line, "done": True}})
        decision = apply_request(body, sent)
        apply_chat_thinking(body)
        # The engine keeps the level this turn ran at under its message id: the page shows it beside
        # the answer's model (GET /earendel/reasoning/applied). Only the engine reads it.
        # Open WebUI's own tasks (a title, tags, follow-ups) carry the same message id: only the answer
        # is recorded.
        task = (__metadata__ or {}).get("task") if isinstance(__metadata__, dict) else None
        turn = __message_id__ or ((__metadata__ or {}).get("message_id") if isinstance(__metadata__, dict) else None)
        if not task and isinstance(turn, str) and 0 < len(turn) <= 80 and isinstance(body.get("options"), dict):
            body["options"]["earendel_turn"] = turn
        messages = body['messages']
        # Do not prefill the response: provider deltas would append to it (55 -> 5555).
        extra = sum(estimate_text(body.get(k)) for k in ("tools", "functions", "response_format"))
        extra += sum(deferred_sizes.values())
        budget = prompt_budget(body.get("model"))
        fitted, action = fit_messages(messages, extra, budget,
                                      model_preflight=has_model_preflight(body.get("model"), __model__))
        if action != "ok":
            body["messages"] = fitted
            print(f"earendel-budget action={action} before={estimate_messages(messages)} "
                  f"after={estimate_messages(fitted)} reserve={extra} budget={budget}", flush=True)
        if contract and contract.get('skill_id') and requested_file({'messages': body['messages']}) != contract:
            raise ValueError(say(skill_input_error(contract)))
        if contract and contract.get('skill_id'):
            # The model selects the action; it must not regenerate source data.
            # Metadata is injected by Open WebUI, not a model-callable argument.
            __metadata__['earendel_skill_request'] = next(m['content'] for m in reversed(body['messages']) if m.get('role') == 'user')
            if contract['skill_id'] == FRONTEND_ID:
                return body
            body['messages'] = [m for m in body['messages'] if m.get('role') == 'system'] + [
                {'role': 'user', 'content': say(EXACT_TXT_TURN)}]
        return body

    async def outlet(self, body, __event_emitter__=None, __user__=None, __metadata__=None):
        messages = body.get("messages") if isinstance(body, dict) else None
        if not isinstance(messages, list):
            return body
        question = ""
        assistant = None
        for message in messages:
            if not isinstance(message, dict):
                continue
            if message.get("role") == "user":
                question = _text_of(message.get("content")) or question
            elif message.get("role") == "assistant":
                assistant = message
        user = (__user__ or {}).get("id") if isinstance(__user__, dict) else None
        chat = (__metadata__ or {}).get('chat_id') or body.get('chat_id')
        if isinstance(assistant, dict) and (__metadata__ or {}).get('earendel_personal_memory') is not False and chat_memory_enabled(user, chat) and pending_memory(user, question):
            content = assistant.get("content") if isinstance(assistant.get("content"), str) else ""
            content = without_saved_claims(content)
            pending = say(PENDING_MEMORY_LINE)
            if pending not in content:
                text = f"{content.rstrip()}\n\n_{pending}_" if content.strip() else f"_{pending}_"
                assistant["content"] = text
                assistant["output"] = [{"type": "message", "role": "assistant", "status": "completed",
                                        "content": [{"type": "output_text", "text": text}]}]
                await _show(__event_emitter__, text)
        notes = [n for n in connector_notes(question) if n not in str((assistant or {}).get("content") or "")]
        if isinstance(assistant, dict) and notes:
            content = assistant.get("content") if isinstance(assistant.get("content"), str) else ""
            added = "\n\n".join(f"_{n}_" for n in notes)
            text = f"{content.rstrip()}\n\n{added}" if content.strip() else added
            assistant["content"] = text
            assistant["output"] = [{"type": "message", "role": "assistant", "status": "completed",
                                    "content": [{"type": "output_text", "text": text}]}]
            await _show(__event_emitter__, text)
        if earendel_tabular is not None and isinstance(assistant, dict) and isinstance(assistant.get("content"), str):
            # An answer about an attached table quotes only figures a query, the card or the exact
            # figures gave (earendel_tabular.guarded_answer). Live final28h: invented client totals.
            guarded = earendel_tabular.guarded_answer(body.get("chat_id"), assistant["content"])
            if guarded != assistant["content"]:
                assistant["content"] = guarded
                # The tool calls and their answers stay in the record: they are the evidence.
                kept = [o for o in assistant.get("output") or [] if isinstance(o, dict) and o.get("type") != "message"]
                assistant["output"] = kept + [{"type": "message", "role": "assistant", "status": "completed",
                                               "content": [{"type": "output_text", "text": guarded}]}]
                await _show(__event_emitter__, guarded)
        if earendel_tabular is not None and isinstance(assistant, dict) and isinstance(assistant.get("content"), str):
            note = earendel_tabular.weekday_note(assistant["content"])
            if note and note not in assistant["content"]:
                text = f"{assistant['content']}\n\n{note}"
                assistant["content"] = text
                kept = [o for o in assistant.get("output") or [] if isinstance(o, dict) and o.get("type") != "message"]
                assistant["output"] = kept + [{"type": "message", "role": "assistant", "status": "completed",
                                               "content": [{"type": "output_text", "text": text}]}]
                await _show(__event_emitter__, text)
        decision = choose(question)
        # A turn on an attached table answers from the table (or says why it cannot): the calculator's
        # refusal never replaces that answer (live H-008: a broken .xlsx).
        table = earendel_tabular is not None and earendel_tabular.is_table_turn(body.get("chat_id"))
        # Only a value the calculator verified replaces the answer: with none, the model's answer stands
        # (audit 2026-11-29: it was replaced by «Non ho un calcolo verificato per questa richiesta»).
        if decision.kind == "calculation" and decision.shown and isinstance(assistant, dict) and not table:
            text = decision.shown
            assistant["content"] = text
            assistant["output"] = [{"type": "message", "role": "assistant", "status": "completed",
                                    "content": [{"type": "output_text", "text": text}]}]
            await _show(__event_emitter__, text)
        return body


def _check():
    original = [{"role": "user", "content": "Preferisco il tè. " + "nota senza cifre. " * 2000 + " Ora scelgo il caffè."},
                {"role": "user", "content": "Qual è la scelta attuale?"}]
    fitted, action = fit_messages(original)
    assert action == "ok" and fitted == original
    assistant_history = [{**original[0], "role": "assistant"}, original[1]]
    shortened, action = fit_messages(assistant_history, budget=4096)
    assert action == "ripetizioni" and shortened[-1] == original[-1]
    assert "Preferisco il tè." in fitted[0]["content"]
    assert "Ora scelgo il caffè." in fitted[0]["content"]
    assert original[0]["content"].count("nota senza cifre") == 2000
    assert fitted[-1] == original[-1]
    assert prompt_budget("qwen3.6:35b-coding") == 257024
    assert prompt_budget("qwen3.8:27b") == prompt_budget("qwen3-vl:8b") == 257024
    assert prompt_budget("qwen3.5:9b") == 27648
    attached = {"files": [{"type": "file", "id": "a", "name": "cassetta.pdf"}], "messages": [{"role": "user", "content": "Qual è il codice riportato nel documento?", "files": [{"type": "file", "id": "a"}]}]}
    assert mark_full_file_context(attached) is True
    answer_documents_directly(attached)
    assert attached["files"][0]["context"] == "full"
    assert attached["messages"][0]["files"][0]["context"] == "full"
    assert attached["options"]["think"] is False
    summary = {"files": [{"type": "file", "id": "a"}], "messages": [{"role": "user", "content": "Riassumi il contratto e spiega quale clausola pesa di più."}]}
    answer_documents_directly(summary)
    assert summary["options"]["think"] is True
    plain = {"messages": [{"role": "user", "content": "Ciao"}]}
    answer_documents_directly(plain)
    assert plain["options"]["think"] is False
    print("ok")


if __name__ == "__main__":
    _check()
