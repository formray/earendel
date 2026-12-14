"""Tables in attached files, read as their rows (standard library only).

Shipped next to Open WebUI in the chat bundle (scripts/bundle-open-webui.sh): serve.py replaces
Open WebUI's CSV loader with `row_documents`, and the chat's `search_document` tool parses the
rows it finds. Open WebUI read every CSV as comma-separated, so "…;79,50" became "…;79" plus a
"None: 50" field and sums came out wrong (final6 retest, 2026-10-30). The rules follow the
developer job's input variants (host/crates/core/src/developer_variants.rs): ";" "," tab and "|"
between fields, decimal commas and thousands dots kept as written.
"""
import csv
import io
import json
import os
import re
import urllib.error
import urllib.request
from datetime import date
from collections import OrderedDict
from decimal import Decimal, InvalidOperation, ROUND_HALF_UP

# A number written with a decimal comma (thousands dots allowed), or with a decimal point (thousands
# commas allowed); currency signs and spaces around it are ignored.
COMMA_DECIMAL = re.compile(r'^[+-]?(?:\d{1,3}(?:\.\d{3})+|\d+)(?:,\d+)?$')
POINT_DECIMAL = re.compile(r'^[+-]?(?:\d{1,3}(?:,\d{3})+|\d+)(?:\.\d+)?$')
AROUND_NUMBERS = '€$£ \u00a0\u202f'

# Tried in this order: a file whose rows all hold one decimal comma is still ";"-separated.
CANDIDATES = (';', '\t', '|', ',')
SAMPLE_LINES = 50


def _count_outside_quotes(line, sep):
    count, quoted = 0, False
    for char in line:
        if char == '"':
            quoted = not quoted
        elif char == sep and not quoted:
            count += 1
    return count


def delimiter(text):
    """The separator between fields, or None when the text is not a table.

    A candidate must appear in the header and at least as often on four rows in five of the sample
    (a decimal comma is never in the header row; a row may carry extra cells)."""
    lines = [line for line in text.lstrip('\ufeff').splitlines() if line.strip()][:SAMPLE_LINES]
    if len(lines) < 2:
        return None
    for sep in CANDIDATES:
        header = _count_outside_quotes(lines[0], sep)
        if header == 0:
            continue
        same = sum(1 for line in lines[1:] if _count_outside_quotes(line, sep) >= header)
        if same * 5 >= (len(lines) - 1) * 4:
            return sep
    return None


def _columns(header):
    names, seen = [], set()
    for index, name in enumerate(header):
        name = name.lstrip('\ufeff').strip() or f'colonna {index + 1}'
        while name in seen:
            name = f'{name} ({index + 1})'
        seen.add(name)
        names.append(name)
    return names


def cells(columns, values):
    """One row as {column: value}; extra values get a name ("colonna 5"), never None."""
    row = {}
    for index, value in enumerate(values):
        name = columns[index] if index < len(columns) else f'colonna {index + 1}'
        row[name] = value.strip()
    for name in columns[len(values):]:
        row[name] = ''
    return row


def parse_line(line, sep, columns):
    values = next(csv.reader([line], delimiter=sep), [])
    return cells(columns, values)


def parse(text, sep=None):
    """{'delimiter', 'columns', 'rows': [{column: value}]}; rows that are all empty are skipped."""
    sep = sep or delimiter(text) or ','
    reader = csv.reader(io.StringIO(text.lstrip('\ufeff')), delimiter=sep)
    header = next(reader, [])
    columns = _columns(header)
    rows = [cells(columns, values) for values in reader if any(v.strip() for v in values)]
    return {'delimiter': sep, 'columns': columns, 'rows': rows}


def row_documents_text(text):
    """One text per row, "column: value" per line."""
    return ['\n'.join(f'{name}: {value}' for name, value in row.items()) for row in parse(text)['rows']]


def row_documents(file_path, encoding):
    """What Open WebUI stores for a CSV: one text per row, "column: value" per line."""
    with open(file_path, newline='', encoding=encoding or 'utf-8') as file:
        return row_documents_text(file.read())


def sample(text, chars):
    """The table's first lines as written, up to `chars`, under one line saying how many rows there are
    and where the rest is: the model reads the columns and a few rows, never the whole table. Live
    final28f: a 174 KB table went whole as 177,615 tokens and no answer came in ten minutes."""
    body = text.lstrip('\ufeff').replace('\r\n', '\n')
    lines = [line for line in body.split('\n') if line.strip()]
    if not lines:
        return ''
    rows = len(parse(text)['rows'])
    kept = [lines[0]]
    size = len(lines[0])
    for line in lines[1:]:
        if size + len(line) + 1 > chars:
            break
        kept.append(line)
        size += len(line) + 1
    shown = len(kept) - 1
    head = (f'[A table of {rows} rows; below, its header and the first {shown} rows as written. For any total, '
            f'count or row over the table use the exact figures in the system message, or call search_document '
            f'(a column name as text takes every row; `where` keeps rows by number, date or value).]')
    return head + '\n' + '\n'.join(kept)


# `where` in search_document: conditions separated by ";", each "column op value" with op one of
# = != > >= < <=; a value is a number (decimal comma or point), a date (dd/mm/yyyy, yyyy-mm-dd, or
# "oggi"/"today") or a text (= and != only, case ignored).
CONDITION = re.compile(r'^\s*(.+?)\s*(>=|<=|!=|<>|=|>|<)\s*(.*?)\s*$')
DATE = re.compile(r'^(?:(\d{1,2})[/.-](\d{1,2})[/.-](\d{4})|(\d{4})-(\d{1,2})-(\d{1,2}))(?:[ T].*)?$')


def _date(value):
    match = DATE.match(value.strip())
    if not match:
        return None
    try:
        if match.group(1):
            return date(int(match.group(3)), int(match.group(2)), int(match.group(1)))
        return date(int(match.group(4)), int(match.group(5)), int(match.group(6)))
    except ValueError:
        return None


def _number(value, comma):
    value = value.strip(AROUND_NUMBERS)
    if comma and COMMA_DECIMAL.match(value):
        return Decimal(value.replace('.', '').replace(',', '.'))
    if not comma and POINT_DECIMAL.match(value):
        return Decimal(value.replace(',', ''))
    return None


def _comma_column(rows, name):
    filled = [(row.get(name) or '').strip(AROUND_NUMBERS) for row in rows]
    filled = [value for value in filled if value]
    return any(',' in value for value in filled) and all(COMMA_DECIMAL.match(value) for value in filled)


def conditions(where, columns, rows, today=None):
    """A function row -> bool for `where`, or an error text naming what is wrong and the columns."""
    today = today or date.today()
    by_name = {name.casefold(): name for name in columns}
    tests = []
    for part in [p for p in re.split(r'[;\n]', where or '') if p.strip()]:
        match = CONDITION.match(part)
        name = by_name.get(match.group(1).strip().strip('"\'').casefold()) if match else None
        if not match or name is None:
            return say(BAD_CONDITION).format(part.strip(), ", ".join(columns))
        op, raw = ('!=' if match.group(2) == '<>' else match.group(2)), match.group(3).strip().strip('"\'')
        when = today if raw.casefold() in ('oggi', 'today') else _date(raw)
        if when is not None:
            tests.append((name, op, 'date', when))
            continue
        comma = _comma_column(rows, name)
        number = _number(raw, ',' in raw) if raw else None
        if number is not None:
            tests.append((name, op, 'number', (number, comma)))
            continue
        if op not in ('=', '!='):
            return say(BAD_OPERATOR).format(part.strip(), op)
        tests.append((name, op, 'text', raw.casefold()))

    def keep(row):
        for name, op, kind, value in tests:
            cell = row.get(name) or ''
            if kind == 'date':
                left, right = _date(cell), value
            elif kind == 'number':
                left, right = _number(cell, value[1]), value[0]
            else:
                left, right = cell.strip().casefold(), value
            if left is None:
                return False
            if not {'=': left == right, '!=': left != right, '>': left > right, '>=': left >= right,
                    '<': left < right, '<=': left <= right}[op]:
                return False
        return True
    return keep


def totals(columns, rows):
    """{column: {'sum', 'rows'[, 'empty']}} for each column whose every non-empty value is a number,
    summed exactly (Decimal) and written as the file writes its numbers.

    A column with a decimal comma anywhere is read the Italian way ("1.200,50"); otherwise a point is
    the decimal mark. Live final27f (2026-11-02): asked for yearly totals of a CSV, the model found
    no row and wrote three totals off by about 400 € each as "calcolato dai dati del file"."""
    result = {}
    for name in columns:
        values = [(row.get(name) or '').strip(AROUND_NUMBERS) for row in rows]
        filled = [value for value in values if value]
        if not filled:
            continue
        if any(',' in value for value in filled) and all(COMMA_DECIMAL.match(value) for value in filled):
            total = sum(Decimal(value.replace('.', '').replace(',', '.')) for value in filled)
            text = format(total, 'f').replace('.', ',')
        elif all(POINT_DECIMAL.match(value) for value in filled):
            text = format(sum(Decimal(value.replace(',', '')) for value in filled), 'f')
        else:
            continue
        result[name] = {'sum': text, 'rows': len(filled)}
        if len(filled) < len(values):
            result[name]['empty'] = len(values) - len(filled)
    return result


YEAR = re.compile(r'(?<!\d)(19\d{2}|20\d{2})(?!\d)')
# A group by a column's values only when it has few: a key per row is no summary.
MAX_GROUPS = 12


def figures(text):
    """The exact totals of a table's numeric columns: over all rows, by year of a date column, by
    each column with 2-12 distinct values, and by year and such a column (at most 24 pairs).
    None when the text is not a table or has no numeric column.

    {'rows', 'columns', 'totals', 'groups': [{'by': [column, 'year' | 'value'], ..., 'values':
    [{'key': [...], 'rows', 'totals'}]}]}"""
    if delimiter(text) is None:
        return None
    table = parse(text)
    columns, rows = table['columns'], table['rows']
    sums = totals(columns, rows)
    if not sums:
        return None
    numeric = list(sums)
    keys = []
    for name in columns:
        if name in numeric:
            continue
        values = [row.get(name, '') for row in rows]
        years = [YEAR.search(value) for value in values]
        if all(years) and len({m.group(1) for m in years}) >= 2:
            keys.append(((name, 'year'), [m.group(1) for m in years]))
        if 2 <= len(set(values)) <= MAX_GROUPS:
            keys.append(((name, 'value'), values))
    by_year = [k for k in keys if k[0][1] == 'year']
    pairs = [(year, other) for year in by_year for other in keys
             if other[0][1] == 'value' and other[0][0] != year[0][0]
             and len(set(year[1])) * len(set(other[1])) <= 2 * MAX_GROUPS]
    groups = []
    for parts in [[k] for k in keys] + [list(p) for p in pairs]:
        # One pass per group, in the order keys first appear (a few MB stay within seconds).
        buckets = {}
        for index, row in enumerate(rows):
            buckets.setdefault(tuple(part[1][index] for part in parts), []).append(row)
        values = [{'key': list(key), 'rows': len(chosen), 'totals': totals(numeric, chosen)} for key, chosen in buckets.items()]
        groups.append({'by': [part[0] for part in parts], 'values': values})
    return {'rows': len(rows), 'columns': columns, 'totals': sums, 'groups': groups}



# Tables of any size are carded and queried by the host's DuckDB (docs/design/big-tables.md,
# host/crates/host/src/tables_route.rs); the chat never embeds or reads them whole.
# JSON Lines, Parquet and SQLite too (docs/design/file-readers.md §6); a plain .json stays text in chat.
TABLE_NAMES = ('.csv', '.tsv', '.xlsx', '.xlsm', '.xls', '.ods', '.xml', '.jsonl', '.ndjson', '.parquet', '.sqlite', '.sqlite3', '.db')
PREVIEW_LINES = 20
PREVIEW_BYTES = 64 * 1024


def is_table_name(name):
    return isinstance(name, str) and name.lower().endswith(TABLE_NAMES)


def host_table(path, name=None, sql=None, limit=None, timeout=120):
    """The host's answer for the table at `path` (an uploaded file): its card without `sql`, else the
    query's result; None when the host is not reachable (a chat in Docker, an older host) or did not
    answer within `timeout` (a first card of a file of several GB; the host goes on preparing it)."""
    url, key = os.environ.get('EARENDEL_TABLES_URL'), os.environ.get('EARENDEL_TABLES_KEY')
    if not url or not key or not path:
        return None
    body = {'path': str(path)}
    if name:
        body['name'] = name
    if sql:
        body['sql'] = sql
    if limit:
        body['limit'] = limit
    request = urllib.request.Request(url, data=json.dumps(body).encode('utf-8'), method='POST',
                                     headers={'Content-Type': 'application/json', 'Authorization': f'Bearer {key}'})
    opener = urllib.request.build_opener(urllib.request.ProxyHandler({}))
    try:
        with opener.open(request, timeout=timeout) as reply:
            return json.loads(reply.read())
    except urllib.error.HTTPError as error:
        try:
            return json.loads(error.read())
        except Exception:
            return None
    except Exception:
        return None


def preview_text(file_path, name=None):
    """What Open WebUI stores (and indexes) for an uploaded CSV: its first lines, never one document
    per row. Live final28f: 874 rows embedded on the CPU kept the chat waiting for twelve minutes."""
    with open(file_path, 'rb') as handle:
        raw = handle.read(PREVIEW_BYTES)
    for encoding in ('utf-8-sig', 'cp1252'):
        try:
            text = raw.decode(encoding)
            break
        except UnicodeDecodeError:
            continue
    else:
        text = raw.decode('utf-8', 'replace')
    lines = [line for line in text.replace('\r\n', '\n').split('\n') if line.strip()][:PREVIEW_LINES + 1]
    head = (f'[A table; below, its first {max(len(lines) - 1, 0)} rows as written. Earendel answers totals, counts '
            f'and filters over all its rows with query_table.]')
    return head + '\n' + '\n'.join(lines)


def workbook_preview_text(file_path):
    """The first rows of each sheet of a workbook, for Open WebUI's store (openpyxl in read-only mode
    streams them; the rest of the sheet is never loaded)."""
    import openpyxl
    book = openpyxl.load_workbook(file_path, read_only=True, data_only=True)
    parts = []
    try:
        for sheet in book.worksheets[:10]:
            rows = []
            for row in sheet.iter_rows(max_row=PREVIEW_LINES + 1, values_only=True):
                cells = ['' if v is None else str(v) for v in row]
                while cells and not cells[-1]:
                    cells.pop()
                if cells:
                    rows.append('\t'.join(cells))
            parts.append(f'Sheet: {sheet.title}\n' + '\n'.join(rows))
    finally:
        book.close()
    return ('[A workbook; below, the first rows of each sheet. Earendel answers totals, counts and filters over '
            'all its rows with query_table.]\n' + '\n\n'.join(parts))


XML_WHOLE_BYTES = 24_000


def xml_text(file_path):
    """What Open WebUI stores for an uploaded XML file: a small one whole (it may be a document, not
    a table), a larger one as its first lines; the host answers over all its records."""
    if os.path.getsize(file_path) <= XML_WHOLE_BYTES:
        with open(file_path, 'rb') as handle:
            return handle.read().decode('utf-8', 'replace')
    return preview_text(file_path)


# The guard on figures (docs/design/big-tables.md §5): an answer about an attached table quotes only
# numbers that came from a query result, the card or the filter's exact figures. The chat's tool
# records results per chat, the filter's outlet checks the answer. Live final28h: Arc listed single
# invoices as client totals, stated as fact.
TABLE_CHATS = OrderedDict()
MAX_CHATS = 50
NUMBER = re.compile(r'(?<![\w/:-])[-+]?\d[\d.,\u00a0\u202f]*(?<=\d)(?![\w/:]|\s?%)')
NOT_A_FIGURE = re.compile(r'^(?:19|20)\d{2}$')
# A turn with a table whose answer quotes figures no query gave, because none answered: the answer
# is kept (a picture or the text may have given them) and the figures are named after it (A8, 0.6.0-rc.1).
NOT_QUERIED_NOTE = ('Attenzione: la tabella allegata non è stata interrogata, quindi queste cifre non vengono da lei '
                    'e vanno verificate: {}.')
UNVERIFIED_NOTE = 'Attenzione: queste cifre non vengono da una query sulla tabella e vanno verificate: {}.'


BAD_CONDITION = 'Condizione non valida: "{}". Scrivi colonna operatore valore (= != > >= < <=), separate da ";". Colonne: {}.'
BAD_OPERATOR = 'Condizione non valida: "{}": {} vuole un numero o una data.'


def app_english():
    """Earendel in English: EARENDEL_LANGUAGE, else the app's `language` file beside arc-settings.json;
    Italian without either (as the host's earendel_i18n and context_budget.app_language)."""
    forced = os.environ.get('EARENDEL_LANGUAGE', '').strip()
    if forced in ('en', 'it'):
        return forced == 'en'
    settings = os.environ.get('EARENDEL_ARC_SETTINGS')
    if not settings:
        return False
    try:
        with open(os.path.join(os.path.dirname(settings), 'language'), encoding='utf-8') as handle:
            return handle.read(16).strip() == 'en'
    except OSError:
        return False


# The lines this module adds to an answer or shows the person, keyed by their Italian (live test
# 2026-11-29: Italian lines in the English app). English first.
ENGLISH = {
    NOT_QUERIED_NOTE: 'Careful: the attached table was not queried, so these figures do not come from it and need checking: {}.',
    UNVERIFIED_NOTE: 'Careful: these figures do not come from a query on the table and need checking: {}.',
    '_Attenzione al calendario: {}._': '_Check the calendar: {}._',
    '{} è {}, non {}': '{} is a {}, not {}',
    '_Attenzione: {}._': '_Careful: {}._',
    'Query su {}: {}': 'Query on {}: {}',
    BAD_CONDITION: 'Invalid condition: "{}". Write column operator value (= != > >= < <=), separated by ";". Columns: {}.',
    BAD_OPERATOR: 'Invalid condition: "{}": {} needs a number or a date.',
}


def say(text):
    """`text` in Earendel's language: its English in English, the Italian as given otherwise."""
    return ENGLISH.get(text, text) if app_english() else text


def unverified_note(figures, queried=True):
    return say(UNVERIFIED_NOTE if queried else NOT_QUERIED_NOTE).format(', '.join(figures))


def query_line(name, sql):
    """The status line that shows the person the query their figures come from."""
    return say('Query su {}: {}').format(name, sql)


def _chat(chat_id):
    entry = TABLE_CHATS.get(chat_id)
    if entry is None:
        entry = TABLE_CHATS[chat_id] = {'figures': set(), 'results': 0}
        while len(TABLE_CHATS) > MAX_CHATS:
            TABLE_CHATS.popitem(last=False)
    TABLE_CHATS.move_to_end(chat_id)
    return entry


def readings(token):
    """The values a written number may mean: «1.234» is 1234 in Italian and 1.234 in English."""
    raw = token.replace('\u00a0', '').replace('\u202f', '').strip('+')
    values = set()
    candidates = []
    if ',' in raw and '.' in raw:
        decimal_mark = ',' if raw.rfind(',') > raw.rfind('.') else '.'
        thousands = '.' if decimal_mark == ',' else ','
        candidates.append(raw.replace(thousands, '').replace(decimal_mark, '.'))
    elif ',' in raw:
        candidates.append(raw.replace('.', '').replace(',', '.'))
        if re.fullmatch(r'-?\d{1,3}(?:,\d{3})+', raw):
            candidates.append(raw.replace(',', ''))
    elif '.' in raw:
        candidates.append(raw)
        if re.fullmatch(r'-?\d{1,3}(?:\.\d{3})+', raw):
            candidates.append(raw.replace('.', ''))
    else:
        candidates.append(raw)
    for c in candidates:
        try:
            values.add(Decimal(c))
        except InvalidOperation:
            continue
    return values


def figures_in(text):
    """{token: values} of the figures in `text`: numbers of at least 100 or with decimals; years,
    dates, times, percentages and small counts are not figures."""
    found = {}
    for match in NUMBER.finditer(text or ''):
        token = match.group(0).rstrip('.,')
        if NOT_A_FIGURE.match(token):
            continue
        values = readings(token)
        if values and any(abs(v) >= 100 or v != v.to_integral_value() for v in values):
            found[token] = values
    return found


ROWS_COUNT = re.compile(r'\((\d+) rows?\)')


def _means(text):
    """The means a verified sum over its verified row count gives (live H-009: monthly means refused):
    in the filter's figures, each sum before «(N rows)» of the same item; in a query's JSON rows, each
    number of a row over a positive whole number of the same row."""
    means = set()
    for item in re.split(r'[;\n]', text or ''):
        count = ROWS_COUNT.search(item)
        if count and int(count.group(1)) > 0:
            for match in NUMBER.finditer(item[:count.start()]):
                for value in readings(match.group(0).rstrip('.,')):
                    means.add(value / int(count.group(1)))
    try:
        rows = json.loads(text) if (text or '').lstrip().startswith('[') else []
    except ValueError:
        rows = []
    for row in rows if isinstance(rows, list) else []:
        if not isinstance(row, list):
            continue
        numbers = []
        for cell in row:
            try:
                numbers.append(Decimal(str(cell)) if isinstance(cell, (int, float, str)) and not isinstance(cell, bool) else None)
            except InvalidOperation:
                numbers.append(None)
        for i, count in enumerate(numbers):
            if count is None or count <= 0 or count != count.to_integral_value():
                continue
            means.update(value / count for j, value in enumerate(numbers) if j != i and value is not None)
    return means


def remember_figures(chat_id, text, result=False):
    """The numbers in `text` (a query result, a card, the filter's figures) may be quoted in `chat_id`,
    and the means they give."""
    if not chat_id:
        return
    entry = _chat(chat_id)
    for values in figures_in(text).values():
        entry['figures'].update(values)
    for match in NUMBER.finditer(text or ''):
        entry['figures'].update(readings(match.group(0).rstrip('.,')))
    entry['figures'].update(_means(text))
    if result:
        entry['results'] += 1


def _matches(value, allowed):
    for known in allowed:
        if value == known:
            return True
        for places in ('1', '0.1', '0.01'):
            if value == known.quantize(Decimal(places), rounding=ROUND_HALF_UP):
                return True
    return False


def _difference(value, allowed):
    """Whether `value` is, to the cent, how much one verified figure differs from another (live csv
    2026-12-05: «−97,94 € dal 2023 al 2024» refused the exact yearly totals beside it). Years are no figures."""
    cents = Decimal('0.01')
    known = {k.quantize(cents) for k in allowed
             if k.is_finite() and not (k == k.to_integral_value() and NOT_A_FIGURE.match(str(int(k))))}
    gap = abs(value).quantize(cents)
    return gap > 0 and any((k - gap) in known for k in known)


def remember_warning(chat_id, warning):
    """A query result's warning (mixed currencies) the answer must relay."""
    if chat_id and warning:
        _chat(chat_id).setdefault('warnings', []).append(warning)


def table_turn(chat_id, on):
    """Whether this turn of `chat_id` carries an attached table (set by the filter's inlet)."""
    if chat_id:
        _chat(chat_id)['active'] = bool(on)


def is_table_turn(chat_id):
    """Whether the inlet marked this turn of `chat_id` as one on an attached table."""
    return bool(chat_id) and bool(TABLE_CHATS.get(chat_id, {}).get('active'))


CURRENCY_CODES = {'EUR', 'USD', 'GBP', 'CHF', 'JPY', 'CNY', 'CAD', 'AUD', 'SEK', 'NOK', 'DKK', 'PLN'}
SYMBOLS = {'€': 'EUR', 'eur': 'EUR', 'euro': 'EUR', '$': 'USD', 'usd': 'USD', 'dollari': 'USD', 'dollaro': 'USD',
           '£': 'GBP', 'gbp': 'GBP', 'sterline': 'GBP', 'chf': 'CHF', 'franchi': 'CHF'}
SYMBOL_NEAR = re.compile(r'^\s{0,2}(€|\$|£|eur|euro|usd|dollari|dollaro|gbp|sterline|chf|franchi)\b|(€|\$|£)\s{0,2}$', re.I)
AGGREGATE = re.compile(r'\b(group\s+by|sum|avg|count|min|max|median)\b', re.I)
ROW_WORDS = re.compile(r'\b(fattur\w*|document\w*|riga|righe|movimento|movimenti|invoice\w*|row|rows|singol\w*)\b', re.I)
SENTENCE_END = re.compile(r'(?<=[.!?;:])\s+(?=[A-ZÀ-Ý*_\-|])|\n')


def remember_result(chat_id, sql, columns, rows):
    """A query result kept with its rows, so a figure is checked against the row it came from."""
    if not chat_id:
        return
    entry = _chat(chat_id)
    results = entry.setdefault('rows', [])
    results.append({'sql': sql or '', 'grouped': bool(AGGREGATE.search(sql or '')), 'columns': columns or [], 'rows': rows or []})
    del results[:-30]


def _cell_values(cell):
    return readings(cell) if isinstance(cell, str) and NUMBER.fullmatch(cell.strip()) else set()


def _currency_of(result, row):
    for cell in row:
        if isinstance(cell, str) and cell.strip().upper() in CURRENCY_CODES:
            return cell.strip().upper()
    found = re.findall(r"'(eur|usd|gbp|chf|jpy)'", result['sql'], re.I)
    return found[0].upper() if len(set(f.lower() for f in found)) == 1 else None


def _labels(entry):
    """Text cells of the kept results: a client, an agent, a region (currencies are checked apart)."""
    labels = set()
    for result in entry.get('rows', []):
        for row in result['rows']:
            for cell in row:
                if isinstance(cell, str) and len(cell.strip()) >= 3 and not NUMBER.fullmatch(cell.strip()) \
                        and cell.strip().upper() not in CURRENCY_CODES and not re.fullmatch(r'[\d/.: -]+', cell):
                    labels.add(cell.strip())
    return labels


def _sentences(answer):
    """(start, end) of each sentence or line."""
    spans, start = [], 0
    for match in SENTENCE_END.finditer(answer):
        spans.append((start, match.start()))
        start = match.end()
    spans.append((start, len(answer)))
    return spans


LIMIT = re.compile(r'\blimit\s+(\d+)', re.I)


def _own_row(entry, result, label):
    """Whether `label` names exactly one row of the row-level `result`, which no LIMIT cut short, and
    no grouped result of the chat names it."""
    name = label.casefold()
    names = lambda row: {c.strip().casefold() for c in row if isinstance(c, str)}
    if sum(1 for row in result['rows'] if name in names(row)) != 1:
        return False
    limit = LIMIT.search(result['sql'])
    if limit and len(result['rows']) >= int(limit.group(1)):
        return False
    return not any(other['grouped'] and any(name in names(row) for row in other['rows']) for other in entry.get('rows', []))


def _row_supports(entry, values, labels_here, symbol, sentence):
    """Whether a kept row holds the figure with the labels its sentence names, from a grouping (or a
    row-level result the sentence presents as a single document), in the currency it is written in."""
    for result in entry.get('rows', []):
        for row in result['rows']:
            if not any(_matches(v, set().union(*[_cell_values(c) for c in row]) or set()) for v in values):
                continue
            cells = {c.strip().casefold() for c in row if isinstance(c, str)}
            if labels_here and not all(label.casefold() in cells for label in labels_here):
                continue
            # A row-level result supports a labelled figure only as the item's own row: the label names
            # this one row of a result no LIMIT cut short, and no grouping gives that label a figure. A label
            # on several rows (a client's invoices) or with a grouped total needs the grouping.
            if labels_here and not result['grouped'] and not ROW_WORDS.search(sentence) and \
                    not all(_own_row(entry, result, label) for label in labels_here):
                continue
            currency = _currency_of(result, row)
            if symbol and currency and symbol != currency:
                continue
            return True
    return False


def unverified(chat_id, answer):
    """None when `chat_id` had no table this turn; else (results, [figures of `answer` not verified]).

    A figure next to a label from a query result (a client, an agent, a region) is verified only by a
    row holding both, from a grouping (not single rows quoted as a client's total), and in the
    currency written next to it. Live final28k: single invoices quoted as clients' totals over 90
    days, a USD amount written with €."""
    entry = TABLE_CHATS.get(chat_id)
    if entry is None or not entry.get('active'):
        return None
    labels = _labels(entry)
    wrong = []
    for start, end in _sentences(answer):
        sentence = answer[start:end]
        # Where each label is named («oak dowels» names «Oak dowel»).
        named = {l: [m.span() for m in re.finditer(r'(?<!\w)' + re.escape(l) + r'(?:e?s)?(?!\w)', sentence, re.I)] for l in labels}
        here = [l for l in labels if named[l]]
        for match in NUMBER.finditer(sentence):
            token = match.group(0).rstrip('.,')
            if NOT_A_FIGURE.match(token):
                continue
            values = readings(token)
            if not values or not any(abs(v) >= 100 or v != v.to_integral_value() for v in values):
                continue
            after, before = sentence[match.end():match.end() + 12], sentence[max(0, match.start() - 3):match.start()]
            near = SYMBOL_NEAR.search(after) or SYMBOL_NEAR.search(before)
            symbol = SYMBOLS.get((near.group(1) or near.group(2)).lower()) if near else None
            # The label of this figure: one named right after it («120 oak dowels»); else the one named
            # nearest before it in its sentence; else the one nearest after it.
            before = {l: min(match.start() - e for s, e in named[l] if e <= match.start()) for l in here
                      if any(e <= match.start() for s, e in named[l])}
            after = {l: min(s - match.end() for s, e in named[l] if s >= match.end()) for l in here
                     if any(s >= match.end() for s, e in named[l])}
            gap = sentence[match.end():]
            adjacent = {l: d for l, d in after.items() if not gap[:d].strip()}
            distance = adjacent or before or after
            nearest = sorted(distance, key=distance.get)[:1]
            if entry.get('rows') and (nearest or symbol):
                if not _row_supports(entry, values, nearest, symbol, sentence):
                    wrong.append(token)
                continue
            if not any(_matches(v, entry['figures']) or _difference(v, entry['figures']) for v in values):
                wrong.append(token)
    return entry['results'], list(dict.fromkeys(wrong))


WEEKDAYS = ('lunedì', 'martedì', 'mercoledì', 'giovedì', 'venerdì', 'sabato', 'domenica')
MONTH_NAMES = ('gennaio', 'febbraio', 'marzo', 'aprile', 'maggio', 'giugno', 'luglio', 'agosto', 'settembre',
               'ottobre', 'novembre', 'dicembre')
DATED_WEEKDAY = re.compile(r'\b(luned[iì]|marted[iì]|mercoled[iì]|gioved[iì]|venerd[iì]|sabato|domenica)\s+(\d{1,2})\s+'
                           r'(gennaio|febbraio|marzo|aprile|maggio|giugno|luglio|agosto|settembre|ottobre|novembre|dicembre)'
                           r'(?:\s+(\d{4}))?', re.I)


WEEKDAYS_EN = ('Monday', 'Tuesday', 'Wednesday', 'Thursday', 'Friday', 'Saturday', 'Sunday')
MONTH_NAMES_EN = ('January', 'February', 'March', 'April', 'May', 'June', 'July', 'August',
                  'September', 'October', 'November', 'December')
_EN_WEEKDAY = r'\b(' + '|'.join(WEEKDAYS_EN) + r'),?\s+'
_EN_MONTH = '(' + '|'.join(MONTH_NAMES_EN) + ')'
DATED_WEEKDAY_EN = re.compile(_EN_WEEKDAY + r'(\d{1,2})\s+' + _EN_MONTH + r'(?:,?\s+(\d{4}))?\b', re.I | re.ASCII)
MONTH_FIRST_WEEKDAY_EN = re.compile(_EN_WEEKDAY + _EN_MONTH + r'\s+(\d{1,2})(?:,?\s+(\d{4}))?\b', re.I | re.ASCII)


def weekday_note(answer, today=None):
    """Check dates written in either language and describe contradictions in the app's language."""
    import datetime as _dt
    today = today or _dt.date.today()
    english = app_english()
    out_days = WEEKDAYS_EN if english else WEEKDAYS
    out_months = MONTH_NAMES_EN if english else MONTH_NAMES
    wrong = []
    for pattern, days, months, day_group, month_group in (
            (DATED_WEEKDAY, WEEKDAYS, MONTH_NAMES, 2, 3),
            (DATED_WEEKDAY_EN, WEEKDAYS_EN, MONTH_NAMES_EN, 2, 3),
            (MONTH_FIRST_WEEKDAY_EN, WEEKDAYS_EN, MONTH_NAMES_EN, 3, 2)):
        for match in pattern.finditer(answer or ''):
            weekday = match[1].casefold()
            if pattern is DATED_WEEKDAY and weekday.endswith('di'):
                weekday = weekday[:-1] + 'ì'
            try:
                said = tuple(name.casefold() for name in days).index(weekday)
                month = tuple(name.casefold() for name in months).index(match[month_group].casefold())
                date = _dt.date(int(match[4] or today.year), month + 1, int(match[day_group]))
            except ValueError:
                continue
            if date.weekday() != said:
                printed = (f'{out_months[month]} {date.day}, {date.year}' if english
                           else f'{date.day} {out_months[month]} {date.year}')
                wrong.append(say('{} è {}, non {}').format(printed, out_days[date.weekday()], out_days[said]))
    return say('_Attenzione al calendario: {}._').format('; '.join(wrong)) if wrong else None


def guarded_answer(chat_id, answer):
    """The answer as it may reach the person: unchanged when every figure is verified; else with a
    note naming the figures that no query gave, saying so when no query answered at all. The answer
    itself is never replaced: a figure may come from a picture or the text beside the table (A8)."""
    found = unverified(chat_id, answer)
    if found is None:
        return answer
    results, wrong = found
    # The model's text stays byte for byte; a note is only appended after it.
    out = answer
    if wrong:
        out += f'\n\n_{unverified_note(wrong[:8], queried=results > 0)}_'
    # A sum over different currencies is named even when the answer forgot to (live final28i).
    warnings = TABLE_CHATS[chat_id].pop('warnings', [])
    if warnings and 'valut' not in answer.lower():
        out += '\n\n' + say('_Attenzione: {}._').format(warnings[-1].split(". ")[0])
    return out
