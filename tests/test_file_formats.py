"""The chat's file tool renders the real format from the content the model writes (Markdown or text).

Live 2026-11-29: a presentation of earendel.io asked as a PDF. The model writes Markdown; the tool must
give a PDF whose pages carry that text (headings, bullets, «—», «€», curly quotes), a Word file, a
spreadsheet, a CSV, and say plainly when a format cannot be made here instead of writing text under a
binary name. Runs with the bundle's libraries when present (python-docx, python-pptx, openpyxl, pypdf)
and without them (Homebrew Python in scripts/check.sh)."""
import os
os.environ.setdefault("EARENDEL_AGENT_OFF", "1")
import asyncio
import csv
import importlib.util
import io
import json
from pathlib import Path
import re
import sys
import unittest
import zipfile
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / 'scripts'))
import write_file_tool as writer

DECK = """# Earendel
La stella più lontana. La mente più vicina.

## Cosa fa Arc
- **Progetti veri** — scrive i file e prova il codice.
- Documenti e tabelle: i totali li calcola Earendel, non il modello.
- Prezzo: 0 € «gratis», “sempre”.

[pagebreak]

## Modelli
| Livello | Modello |
|---|---|
| Light | Qwen3.5 4B |
| Medium | Gemma 4 26B |
"""


def pdf_text(payload):
    """The text shown on each page, read from the PDF's own content streams."""
    pages = []
    for stream in re.findall(rb'stream\n(.*?)\nendstream', payload, re.S):
        shown = re.findall(rb'\(((?:\\.|[^\\)])*)\)\s*Tj', stream)
        pages.append(' '.join(re.sub(rb'\\(.)', rb'\1', s).decode('cp1252') for s in shown))
    return pages


class FormatTests(unittest.TestCase):
    # The plain writer (no PDF library, as under scripts/check.sh's Python) is pinned in these tests: they
    # read its own content streams. The bundle's fpdf2 writer is read back with pypdf in RichPdfTests.
    @patch.dict(sys.modules, {'fpdf': None})
    def test_pdf_pages_carry_the_markdown_text_without_its_marks(self):
        _name, payload = writer.prepare('Earendel-presentazione.pdf', DECK)
        pages = pdf_text(payload)
        self.assertEqual(len(pages), 2, 'a [pagebreak] line starts a new page')
        text = ' '.join(pages)
        for words in ('Earendel', 'La stella più lontana.', 'Progetti veri — scrive', '0 € «gratis», “sempre”', 'Gemma 4 26B'):
            self.assertIn(words, text)
        self.assertNotIn('**', text)
        self.assertNotIn('## ', text)
        self.assertNotIn('|---', text)
        self.assertIn(b'Helvetica-Bold', payload, 'headings are set in bold')

    @patch.dict(sys.modules, {'fpdf': None})
    def test_pdf_lines_stay_inside_the_page(self):
        """Rendered live content: «POTREBBE USCIRE DAL BORDO DESTRO DELLA PAGINA» at 22 pt bold capitals is
        about 710 pt wide, past the 495 pt between the margins; a character count let it run off the page."""
        heading = '# UN TITOLO MOLTO LUNGO IN MAIUSCOLO CHE POTREBBE USCIRE DAL BORDO DESTRO DELLA PAGINA'
        lines = re.findall(rb'BT /F2 22 Tf 50 \d+ Td \(([^)]*)\) Tj ET', writer.prepare('a.pdf', heading)[1])
        self.assertGreaterEqual(len(lines), 3)
        self.assertTrue(all(len(line) <= 34 for line in lines), lines)
        text = ' '.join(pdf_text(writer.prepare('a.pdf', 'Richiesta → consegna, *Esempio illustrativo*.')[1]))
        self.assertIn('Richiesta -> consegna, Esempio illustrativo.', text)

    def test_pdf_is_checked_before_it_is_announced(self):
        self.assertTrue(writer.pdf_readable(writer.prepare('a.pdf', DECK)[1], DECK))
        self.assertFalse(writer.pdf_readable(b'%PDF-1.4\n%%EOF\n', DECK))
        with patch.object(writer, 'pdf_bytes', lambda text: b'%PDF-1.4\n%%EOF\n'):
            with self.assertRaises(ValueError):
                writer.prepare('a.pdf', DECK)

    def test_docx_has_bold_headings_and_the_text(self):
        _name, payload = writer.prepare('earendel.docx', DECK)
        with zipfile.ZipFile(io.BytesIO(payload)) as archive:
            document = archive.read('word/document.xml').decode()
        # A bold run ends where «**Progetti veri**» ends: the paragraph's text is read across its runs.
        paragraphs = [''.join(re.findall(r'<w:t[^>]*>([^<]*)</w:t>', p)) for p in re.findall(r'<w:p[ >].*?</w:p>', document)]
        self.assertTrue(any('Progetti veri — scrive' in p for p in paragraphs), paragraphs)
        self.assertIn('<w:b/>', document)
        self.assertNotIn('**', document)
        self.assertNotIn('## ', document)

    def test_a_markdown_table_becomes_rows_in_xlsx_and_csv(self):
        _name, sheet = writer.prepare('modelli.xlsx', DECK)
        with zipfile.ZipFile(io.BytesIO(sheet)) as archive:
            xml = archive.read('xl/worksheets/sheet1.xml').decode()
        self.assertIn('>Livello<', xml)
        self.assertIn('>Gemma 4 26B<', xml)
        self.assertNotIn('---', xml)
        _name, data = writer.prepare('modelli.csv', DECK)
        self.assertEqual(list(csv.reader(io.StringIO(data.decode()))),
                         [['Livello', 'Modello'], ['Light', 'Qwen3.5 4B'], ['Medium', 'Gemma 4 26B']])
        # A CSV written as CSV stays as written.
        self.assertEqual(writer.prepare('a.csv', 'a,b\n1,2\n')[1], b'a,b\n1,2\n')

    def test_markdown_and_text_are_written_as_given(self):
        self.assertEqual(writer.prepare('deck.md', DECK)[1], DECK.encode())
        self.assertEqual(writer.prepare('deck.txt', DECK)[1], DECK.encode())

    def test_pptx_is_made_with_the_bundle_library_or_refused_plainly(self):
        if importlib.util.find_spec('pptx') is not None:
            _name, payload = writer.prepare('earendel.pptx', DECK)
            from pptx import Presentation
            deck = Presentation(io.BytesIO(payload))
            titles = [s.shapes.title.text for s in deck.slides]
            self.assertEqual(titles[:2], ['Earendel', 'Cosa fa Arc'])
        with patch.dict(sys.modules, {'pptx': None}):
            with self.assertRaises(ValueError) as refused:
                writer.prepare('earendel.pptx', DECK)
        self.assertIn('PDF', str(refused.exception))
        self.assertIn('Word', str(refused.exception))

    def test_formats_that_cannot_be_made_are_refused_plainly_not_written_as_text(self):
        for name in ('a.doc', 'a.xls', 'a.ppt', 'a.key', 'a.pages', 'a.odt'):
            with self.subTest(name=name):
                with self.assertRaises(ValueError) as refused:
                    writer.prepare(name, DECK)
                self.assertIn('PDF', str(refused.exception))

    def test_binary_formats_without_a_writer_are_never_text_under_their_name(self):
        """Live test 2026-11-30, item 17 (defect 16): Markdown was saved as `the-lantern.epub`, which no
        reader opens. A binary format the tool has no writer for is refused with what it can make and
        that such a file is made by running a short program; text formats stay written as given."""
        for name in ('a.mp3', 'a.mp4', 'a.gif', 'a.png', 'a.jpg', 'a.sqlite', 'a.db', 'a.zip', 'a.tar',
                     'a.wav', 'a.webp', 'a.mobi', 'a.bin'):
            with self.subTest(name=name):
                with self.assertRaises(ValueError) as refused:
                    writer.prepare(name, DECK)
                said = str(refused.exception)
                self.assertIn('PDF', said)
                self.assertIn('EPUB', said)
                self.assertIn('programma', said)
        for name in ('a.tex', 'a.sql', 'a.yaml', 'a.xml', 'a.ini', 'a.toml', 'a.sh', 'a.html', 'a.css', 'a.js', 'a.json',
                     'a.svg', 'a.srt', 'a.vtt', 'a.ics', 'a.vcf', 'a.bib', 'a.rs', 'a.go', 'a.Makefile', 'Dockerfile',
                     # Every plain-text kind a person may ask for (live test 2026-11-30, item 20): never refused for its suffix.
                     'a.py', 'a.ts', 'a.c', 'a.h', 'a.cpp', 'a.java', 'a.rb', 'a.php', 'a.swift', 'a.kt', 'a.log', '.env',
                     'app.env', 'a.dot', 'a.gpx', 'a.geojson', 'a.ipynb', 'a.md', 'a.txt', 'a.tsv', 'a.yml', 'a.cfg'):
            with self.subTest(name=name):
                self.assertEqual(writer.prepare(name, 'x = 1\n')[1], b'x = 1\n')


STORY = """# The Lantern

## Chapter 1: The Keeper's Hour
Elias climbed the **hundred** steps at dusk.

The lamp waited, *cold* & silent <as ever>.

## Chapter 2: The Storm
- Wind
- Rain

## Chapter 3: Morning
The ship came home.
"""


class EpubTests(unittest.TestCase):
    """Live test 2026-11-30, item 17: «Make an EPUB of a three-chapter short story about a lighthouse» gave
    2,440 bytes of Markdown named `.epub` (`unzip`: not a zip). The tool writes a real EPUB 3, checked here by
    reading the bytes back with zipfile and ElementTree, not with the writer's own code."""

    def setUp(self):
        self.name, self.payload = writer.prepare('the-lantern.epub', STORY)
        self.archive = zipfile.ZipFile(io.BytesIO(self.payload))

    def test_the_container_is_an_epub_zip_with_the_mimetype_first_and_stored(self):
        first = self.archive.infolist()[0]
        self.assertEqual(first.filename, 'mimetype')
        self.assertEqual(first.compress_type, zipfile.ZIP_STORED)
        self.assertEqual(self.archive.read('mimetype'), b'application/epub+zip')
        self.assertEqual(self.payload[30:38], b'mimetype')
        self.assertIsNone(self.archive.testzip())

    def test_the_package_lists_every_chapter_in_order_and_each_is_xhtml_with_its_text(self):
        import xml.etree.ElementTree as ET
        container = ET.fromstring(self.archive.read('META-INF/container.xml'))
        ns = {'c': 'urn:oasis:names:tc:opendocument:xmlns:container', 'o': 'http://www.idpf.org/2007/opf',
              'x': 'http://www.w3.org/1999/xhtml', 'dc': 'http://purl.org/dc/elements/1.1/'}
        opf_path = container.find('c:rootfiles/c:rootfile', ns).get('full-path')
        opf = ET.fromstring(self.archive.read(opf_path))
        base = opf_path.rsplit('/', 1)[0] + '/' if '/' in opf_path else ''
        self.assertEqual(opf.get('version'), '3.0')
        self.assertEqual(opf.find('o:metadata/dc:title', ns).text, 'The Lantern')
        self.assertTrue(opf.find('o:metadata/dc:identifier', ns).text)
        self.assertTrue(opf.find('o:metadata/dc:language', ns).text)
        items = {i.get('id'): i for i in opf.findall('o:manifest/o:item', ns)}
        self.assertTrue(any('nav' in (i.get('properties') or '') for i in items.values()))
        spine = [items[r.get('idref')].get('href') for r in opf.findall('o:spine/o:itemref', ns)]
        texts = []
        for href in spine:
            page = ET.fromstring(self.archive.read(base + href))
            texts.append(''.join(page.find('x:body', ns).itertext()))
        chapters = [t for t in texts if 'Chapter' in t]
        self.assertEqual(len(chapters), 3)
        self.assertIn("Chapter 1: The Keeper's Hour", chapters[0])
        self.assertIn('Elias climbed the hundred steps at dusk.', chapters[0])
        self.assertIn('cold & silent <as ever>', chapters[0])
        self.assertNotIn('**', chapters[0])
        self.assertIn('Wind', chapters[1])
        self.assertIn('The ship came home.', chapters[2])
        nav = next(i for i in items.values() if 'nav' in (i.get('properties') or ''))
        links = ET.fromstring(self.archive.read(base + nav.get('href'))).findall('.//x:a', ns)
        self.assertEqual([a.text for a in links][-3:], ["Chapter 1: The Keeper's Hour", 'Chapter 2: The Storm', 'Chapter 3: Morning'])


# Live 2026-11-30 (output/prova-dal-vivo-2026-11-30, item 2): the model wrote «**Total due: EUR 292.80**»
# and a Markdown table; the PDF had the total in the regular face and the table as words in one line.
INVOICE = """# Invoice

**Invoice date:** 30 November 2026

| Description | Hours | Rate (EUR/h) | Amount (EUR) |
|-------------|-------|--------------|--------------|
| Consulting | 3 | 80 | 240 |
| Design workshop with a long description that has to wrap inside its own cell of the table | 2 | 95 | 190 |

Subtotal: EUR 430.00
VAT (22%): EUR 94.60
**Total due: EUR 524.60**

*Thank you* — see [our terms](https://example.com/terms) for «details», “quotes” and 10 € fees.

1. First step
2. Second step
   - a nested point
- a bullet

***

```
let total = 524.60;
```

[pagebreak]

# Second page
"""


class DocumentModelTests(unittest.TestCase):
    """How the Markdown is read for PDF and Word: pure Python, so it runs under every interpreter."""

    def test_bold_italic_code_and_links_become_runs(self):
        runs = writer.md_runs('a **Total: 5 €** and *thanks* `x=1` [terms](https://e.x/t) end')
        self.assertIn(('Total: 5 €', True, False, False, None), runs)
        self.assertIn(('thanks', False, True, False, None), runs)
        self.assertIn(('x=1', False, False, True, None), runs)
        self.assertIn(('terms', False, False, False, 'https://e.x/t'), runs)
        self.assertEqual(writer.plain(runs), 'a Total: 5 € and thanks x=1 terms end')

    def test_blocks_keep_tables_lists_rules_code_and_page_breaks(self):
        blocks = writer.md_document(INVOICE)
        kinds = [block[0] for block in blocks]
        self.assertEqual(kinds.count('table'), 1)
        table = next(block for block in blocks if block[0] == 'table')
        self.assertEqual(table[1][0], ['Description', 'Hours', 'Rate (EUR/h)', 'Amount (EUR)'])
        self.assertEqual(len(table[1]), 3, 'the separator row is not a row')
        self.assertEqual(writer.column_aligns(table[1], table[2]), ['L', 'R', 'R', 'R'])
        items = [block for block in blocks if block[0] == 'item']
        self.assertEqual([(level, label) for _k, level, label, _r in items],
                         [(0, '1.'), (0, '2.'), (1, None), (0, None)])
        self.assertIn('rule', kinds)
        self.assertIn('break', kinds)
        self.assertIn(('code', 'let total = 524.60;'), blocks)
        self.assertEqual([b[1] for b in blocks if b[0] == 'heading'], [1, 1])


def fpdf_present():
    return importlib.util.find_spec('fpdf') is not None and importlib.util.find_spec('pypdf') is not None


@unittest.skipUnless(fpdf_present(), 'the bundle\'s fpdf2 and pypdf (packaging/open-webui/requirements.txt)')
class RichPdfTests(unittest.TestCase):
    """The PDF as the bundle makes it, read back with pypdf: fonts, positions, links, pages."""

    @classmethod
    def setUpClass(cls):
        from pypdf import PdfReader
        cls.reader = PdfReader(io.BytesIO(writer.prepare('invoice.pdf', INVOICE)[1]))
        cls.parts = []
        def visit(text, cm, tm, font, size):
            if text.strip():
                cls.parts.append((text.strip(), tm[4] + cm[4], tm[5] + cm[5], str((font or {}).get('/BaseFont', '')), size))
        cls.reader.pages[0].extract_text(visitor_text=visit)

    def part(self, text):
        return next(p for p in self.parts if p[0] == text)

    def test_bold_and_italic_inside_the_text_are_kept(self):
        self.assertTrue(self.part('Total due: EUR 524.60')[3].endswith('Bold'))
        self.assertFalse(self.part('Subtotal: EUR 430.00')[3].endswith('Bold'))
        self.assertTrue(self.part('Invoice date:')[3].endswith('Bold'))
        self.assertTrue(self.part('Thank you')[3].endswith('Italic'))
        self.assertGreater(self.part('Invoice')[4], self.part('Subtotal: EUR 430.00')[4], 'a heading is larger')

    def test_a_table_is_drawn_in_columns_with_a_bold_header_and_numbers_right(self):
        header = {name: self.part(name) for name in ('Description', 'Hours', 'Rate (EUR/h)', 'Amount (EUR)')}
        self.assertTrue(all(p[3].endswith('Bold') for p in header.values()))
        row = [self.part(text) for text in ('Consulting', '3', '80', '240')]
        self.assertEqual(len({round(p[2]) for p in row}), 1, 'one row, one line')
        xs = [p[1] for p in row]
        self.assertEqual(xs, sorted(xs), 'cells side by side, in order')
        self.assertGreater(self.part('3')[1], header['Hours'][1], 'a number is right-aligned in its column')
        self.assertLess(self.part('Consulting')[1] - header['Description'][1], 1)
        wrapped = [p for p in self.parts if p[1] == self.part('Consulting')[1] and p[2] < self.part('Consulting')[2]
                   and p[2] > self.part('Subtotal: EUR 430.00')[2]]
        self.assertGreaterEqual(len(wrapped), 2, 'the long cell wraps inside its column')
        content = self.reader.pages[0].get_contents().get_data()
        self.assertRegex(content, rb'\bre\b|\bl\b', 'cell borders are drawn')

    def test_signs_links_code_and_page_numbers(self):
        text = self.reader.pages[0].extract_text()
        for words in ('«details»', '“quotes”', '10 €', '—'):
            self.assertIn(words, text)
        uris = [a.get_object()['/A']['/URI'] for a in self.reader.pages[0].get('/Annots', [])]
        self.assertIn('https://example.com/terms', uris)
        self.assertTrue(any('Courier' in p[3] for p in self.parts if 'total' in p[0]), 'code in a monospaced face')
        self.assertEqual(len(self.reader.pages), 2, 'a [pagebreak] line starts a page')
        self.assertIn('1 / 2', text)
        fonts = [f.get_object()['/BaseFont'] for f in self.reader.pages[0]['/Resources']['/Font'].values()]
        self.assertTrue(any('Arial' in str(f) for f in fonts), 'the TrueType face is embedded')

    def test_without_the_mac_fonts_the_core_fonts_still_print_euro_accents_and_quotes(self):
        from pypdf import PdfReader
        with patch.object(writer, 'FONT_DIR', '/nonexistent'):
            payload = writer.prepare('a.pdf', '| a | b |\n|---|---|\n| **x** €5 | 1 |\n\n«q» “c” — àèé ✓ 🌍')[1]
        text = PdfReader(io.BytesIO(payload)).pages[0].extract_text()
        for words in ('€5', '«q» “c” — àèé'):
            self.assertIn(words, text)


LIGHTHOUSES = """# Lighthouses

## Table of Contents

- Introduction
- How they work
- Today

## Introduction

Lighthouses guided ships along dangerous coasts for centuries.

## How they work

A lamp and a lens send a beam far out to sea.

### The lens

A Fresnel lens bends the light into one beam.

## Today

Most lighthouses are automated.
"""

DECEMBER = """# December 2026

| Mon | Tue | Wed | Thu | Fri | Sat | Sun |
|---|---|---|---|---|---|---|
|  | 1 | 2 | 3 | 4 | 5 | 6 |
| 7 | 8 | 9 | 10 | 11 | 12 | 13 |
| 14 | 15 | 16 | 17 | 18 | 19 | 20 |
| 21 | 22 | 23 | 24 | **25** | **26** | 27 |
| 28 | 29 | 30 | 31 |  |  |  |

- Friday 25 December: Christmas Day
"""


@unittest.skipUnless(fpdf_present(), 'the bundle\'s fpdf2 and pypdf (packaging/open-webui/requirements.txt)')
class PdfOutlineAndTableTests(unittest.TestCase):
    """Live 2026-11-30 (f711d93c, items 39 and 40): a PDF asked «with a table of contents» had a bullet list
    with no page numbers and no outline; a one-month calendar table filled only the top quarter of the page."""

    @staticmethod
    def read(content, name='a.pdf'):
        from pypdf import PdfReader
        return PdfReader(io.BytesIO(writer.prepare(name, content)[1]))

    def test_headings_are_the_outline_and_a_contents_heading_lists_them_with_pages(self):
        reader = self.read(LIGHTHOUSES)
        def titles(items):
            return [titles(i) if isinstance(i, list) else i.title for i in items]
        self.assertEqual(titles(reader.outline), ['Lighthouses', ['Introduction', 'How they work', ['The lens'], 'Today']])
        contents = reader.pages[0].extract_text()
        for name in ('Introduction', 'How they work', 'The lens', 'Today'):
            self.assertRegex(contents, re.escape(name) + r'[ .]*\d', f'{name} with its page number')
        self.assertNotIn('•', contents, 'the model\'s own list is replaced by the real contents')
        body = ''.join(page.extract_text() for page in reader.pages[1:])
        self.assertIn('Fresnel', body)
        # Italian, and a [TOC] marker.
        italian = self.read('# Fari\n\n## Indice\n\n## Storia\n\nTesto.\n')
        self.assertRegex(italian.pages[0].extract_text(), r'Storia[ .]*\d')
        marked = self.read('# Guide\n\n[TOC]\n\n## Part one\n\nText.\n')
        self.assertRegex(marked.pages[0].extract_text(), r'Part one[ .]*\d')
        self.assertNotIn('[TOC]', marked.pages[0].extract_text())
        # Without a contents heading: the outline only, no extra page.
        plain_doc = self.read('# Notes\n\n## One\n\nText.\n')
        self.assertEqual(len(plain_doc.pages), 1)
        self.assertEqual(titles(plain_doc.outline), ['Notes', ['One']])

    def test_a_table_that_is_the_page_fills_its_width_and_height(self):
        reader = self.read(DECEMBER, 'December-2026-calendar.pdf')
        page = reader.pages[0]
        width, height = float(page.mediabox.width), float(page.mediabox.height)
        spots = {}
        def visit(text, cm, tm, font, size):
            if text.strip():
                spots.setdefault(text.strip(), (tm[4] + cm[4], tm[5] + cm[5]))
        page.extract_text(visitor_text=visit)
        self.assertGreater(spots['Sun'][0] - spots['Mon'][0], 0.6 * width, 'the columns span the page')
        self.assertGreater(spots['Mon'][1] - spots['28'][1], 0.45 * height, 'the rows fill the page')
        self.assertEqual(len(reader.pages), 1)
        # A table among long text keeps its own size.
        prose = 'Text of a report. ' * 60
        mixed = self.read(f'# Report\n\n{prose}\n\n| a | b |\n|---|---|\n| 1 | 2 |\n| 3 | 4 |\n| 5 | 6 |\n\n{prose}\n')
        spots.clear()
        mixed.pages[0].extract_text(visitor_text=visit)
        self.assertLess(spots['b'][0] - spots['a'][0], 0.3 * width)
        # Columns that do not fit across a portrait page: a landscape one, still one page.
        head = '| Category | ' + ' | '.join(f'Month {m:02d} total' for m in range(1, 13)) + ' |'
        body = '\n'.join(f'| Cat {i} | ' + ' | '.join(['1234.50'] * 12) + ' |' for i in range(6))
        wide = self.read(f'# Budget\n\n{head}\n|' + '---|' * 13 + f'\n{body}\n')
        self.assertGreater(float(wide.pages[0].mediabox.width), float(wide.pages[0].mediabox.height))
        self.assertEqual(len(wide.pages), 1)

    def test_a_short_note_after_a_page_filling_table_stays_on_its_page(self):
        # Live 2026-11-30 (00f62257, 5b): the model's own December calendar, a --- line, then two notes: the
        # notes went alone to a second page, so a printable one-month calendar was two sheets.
        live = ('# December 2026\n\n**Tuesday – 31 December 2026**\n\n| Mon | Tue | Wed | Thu | Fri | Sat | Sun |\n'
                '|-----|-----|-----|-----|-----|-----|-----|\n|     | 1   | 2   | 3   | 4   | 5   | 6   |\n'
                '| 7   | 8   | 9   | 10  | 11  | 12  | 13  |\n| 14  | 15  | 16  | 17  | 18  | 19  | 20  |\n'
                '| 21  | 22  | 23  | 24  | 25  | 26  | 27  |\n| 28  | 29  | 30  | 31  |     |     |     |\n\n---\n\n'
                "Notes:\n\n- 25 December – Christmas\n- 31 December – New Year's Eve\n")
        reader = self.read(live, 'December-2026-calendar.pdf')
        self.assertEqual(len(reader.pages), 1)
        text = reader.pages[0].extract_text()
        self.assertIn("New Year's Eve", text)
        page = reader.pages[0]
        spots = {}
        page.extract_text(visitor_text=lambda t, cm, tm, f, s: t.strip() and spots.setdefault(t.strip(), tm[5] + cm[5]))
        self.assertGreater(spots['Mon'] - spots['28'], 0.45 * float(page.mediabox.height), 'the rows still fill the page')
        # A [pagebreak] line still starts a new page.
        self.assertEqual(len(self.read('# One\n\nText.\n\n[pagebreak]\n\n# Two\n\nText.\n').pages), 2)


# Acceptance 2026-11-30 (accept-261130-9cbc5bb726ea, case 2): «Make me a one-page PDF invoice for 3 hours of
# consulting at 80 euros an hour, with a total.» The model wrote three --- lines as separators and the PDF
# had four pages, each mostly empty. Trimmed; the name in «From» replaced.
SEPARATED_INVOICE = """# INVOICE

**Invoice number:** INV-2026-031
**Date:** 30 November 2026

---

**From:**
Your name
Consulting

**Bill to:**
Client Name
Client Address

---

| Description | Qty | Rate | Amount |
|---|---|---|---|
| Consulting services | 3 hours | €80 / hour | €240.00 |

---

**Subtotal:** €240.00
**VAT:** €0.00
**Total due:** €240.00

Thank you for your business.
"""


class RuleIsNotAPageTests(unittest.TestCase):
    """A --- line is a rule, as in any Markdown; only a [pagebreak] line starts a new page or slide."""

    def test_the_model_reads_rules_not_page_breaks(self):
        kinds = [block[0] for block in writer.md_document(SEPARATED_INVOICE)]
        self.assertNotIn('break', kinds)
        self.assertEqual(kinds.count('rule'), 3)
        self.assertNotIn('break', [kind for kind, _value in writer.md_blocks(SEPARATED_INVOICE)])
        self.assertNotIn('break', [kind for kind, _value in writer.md_blocks('a\n\n***\n\nb\n\n___\n\nc')])

    @patch.dict(sys.modules, {'fpdf': None})
    def test_the_plain_pdf_invoice_is_one_page_and_a_marker_still_breaks(self):
        self.assertEqual(len(pdf_text(writer.prepare('invoice.pdf', SEPARATED_INVOICE)[1])), 1)
        self.assertEqual(len(pdf_text(writer.prepare('a.pdf', '# One\n\n[pagebreak]\n\n# Two\n')[1])), 2)

    @unittest.skipUnless(fpdf_present(), 'the bundle\'s fpdf2 and pypdf')
    def test_the_pdf_invoice_is_one_page_and_a_marker_still_breaks(self):
        from pypdf import PdfReader
        reader = PdfReader(io.BytesIO(writer.prepare('invoice.pdf', SEPARATED_INVOICE)[1]))
        self.assertEqual(len(reader.pages), 1)
        text = reader.pages[0].extract_text()
        for words in ('INVOICE', 'Bill to:', 'Consulting services', 'Total due:'):
            self.assertIn(words, text)
        self.assertEqual(len(PdfReader(io.BytesIO(writer.prepare('a.pdf', '# One\n\nText.\n\n[pagebreak]\n\n# Two\n')[1])).pages), 2)
        self.assertEqual(len(PdfReader(io.BytesIO(writer.prepare('a.pdf', '# One\n\nText.\n\n[Page Break]\n\n# Two\n')[1])).pages), 2)

    def test_the_word_invoice_has_no_page_break(self):
        def document(text):
            with zipfile.ZipFile(io.BytesIO(writer.prepare('invoice.docx', text)[1])) as archive:
                return archive.read('word/document.xml').decode()
        self.assertNotIn('w:type="page"', document(SEPARATED_INVOICE))
        self.assertIn('w:type="page"', document('# One\n\n[pagebreak]\n\n# Two\n'))

    @unittest.skipUnless(importlib.util.find_spec('pptx'), 'requires the shipped PowerPoint reader')
    def test_rules_do_not_make_slides(self):
        from pptx import Presentation
        def slides(text):
            return len(Presentation(io.BytesIO(writer.prepare('a.pptx', text)[1])).slides)
        # The invoice's lines overflow one slide into its measured continuation, under the same title; before,
        # each --- began a slide with no title.
        deck = Presentation(io.BytesIO(writer.prepare('invoice.pptx', SEPARATED_INVOICE)[1]))
        self.assertEqual({slide.shapes.title.text for slide in deck.slides}, {'INVOICE'})
        self.assertEqual(slides('## One\n- a\n\n***\n\n- b\n'), 1)
        self.assertEqual(slides('## One\n- a\n\n[pagebreak]\n\n- b\n'), 2)


# Live 2026-11-30 (item 4): every cell an inline string, typed totals, the sheet named «Foglio» in English.
BUDGET = """# Monthly Budget — Illustrative 2026 (replace values with actual figures)

| Category | Jan | Feb | Mar | Total |
|---|---:|---:|---:|---:|
| Housing | 1,500 | 1500 | 1550 | 4550 |
| Groceries | 520.50 | 540 | 560 | 1620.5 |
| **Total** | **2020.5** | **2040** | **2110** | **6170.5** |

# Rates

| Item | Rate | Price | Due | Code | Formula |
|---|---|---|---|---|---|
| VAT | 22% | € 1.234,50 | 2026-12-31 | 00123 | =C2*B2 |
| Fee | 5.5% | $80 | 31/12/2026 | A-7 | =SUM(C2:C3) |
"""


def sheet_xml(payload):
    with zipfile.ZipFile(io.BytesIO(payload)) as archive:
        return {name: archive.read(name).decode() for name in archive.namelist()}


class XlsxTests(unittest.TestCase):
    def test_numbers_are_numbers_and_typed_totals_become_sums(self):
        parts = sheet_xml(writer.prepare('budget.xlsx', BUDGET)[1])
        first = parts['xl/worksheets/sheet1.xml']
        self.assertRegex(first, r'<c r="B2"[^>]*><v>1500</v></c>', 'a number, not a string')
        self.assertRegex(first, r'<c r="B3"[^>]*><v>520.5</v></c>')
        self.assertRegex(first, r'<c r="B4"[^>]*><f>SUM\(B2:B3\)</f><v>2020.5</v></c>', 'the typed total row is a sum')
        self.assertRegex(first, r'<c r="E2"[^>]*><f>SUM\(B2:D2\)</f><v>4550</v></c>', 'the typed total column is a sum')
        self.assertIn('state="frozen"', first)
        self.assertIn('<cols>', first)
        self.assertIn('fullCalcOnLoad="1"', parts['xl/workbook.xml'])

    def test_headings_name_the_sheets_and_formulas_dates_percent_currency(self):
        parts = sheet_xml(writer.prepare('budget.xlsx', BUDGET)[1])
        names = re.findall(r'<sheet name="([^"]+)"', parts['xl/workbook.xml'])
        self.assertEqual(names, ['Monthly Budget — Illustrative', 'Rates'])
        second = parts['xl/worksheets/sheet2.xml']
        self.assertRegex(second, r'<c r="B2"[^>]*><v>0.22</v></c>')
        self.assertRegex(second, r'<c r="C2"[^>]*><v>1234.5</v></c>')
        self.assertRegex(second, r'<c r="D2"[^>]*><v>46387</v></c>', 'a date is a date serial')
        self.assertRegex(second, r'<c r="D3"[^>]*><v>46387</v></c>')
        self.assertRegex(second, r'<c r="E2" [^>]*t="inlineStr"><is><t[^>]*>00123</t>', 'a code keeps its zeros')
        self.assertIsNone(writer.xlsx_number('4111111111111111'), 'sixteen digits stay text, not a rounded number')
        self.assertEqual(writer.xlsx_number('123456789012345'), (123456789012345, 'int'))
        # Live c9f784142: a mortgage rate written 0.032 became 32 (read as «0.032» thousands).
        self.assertEqual(writer.xlsx_number('0.032'), (0.032, 'int'))
        self.assertEqual(writer.xlsx_number('0,125'), (0.125, 'int'))
        self.assertEqual(writer.xlsx_number('1.500'), (1500, 'thousands'), 'a whole part of 1-999 still groups thousands')
        self.assertRegex(second, r'<c r="F2"[^>]*><f>C2\*B2</f><v>271.59</v></c>')
        self.assertRegex(second, r'<c r="F3"[^>]*><f>SUM\(C2:C3\)</f><v>1314.5</v></c>')

    def test_headingless_budget_uses_the_workbook_title_across_app_languages(self):
        for english, filename, content, title in [
                (False, 'Monthly Budget.xlsx', 'Category,Amount\nRent,800', 'Monthly Budget'),
                (True, 'Spese mensili.xlsx', 'Categoria,Importo\nAffitto,800', 'Spese mensili')]:
            with self.subTest(title=title), patch.object(writer, 'earendel_english', lambda: english):
                xml = sheet_xml(writer.prepare(filename, content)[1])['xl/workbook.xml']
                self.assertIn(f'<sheet name="{title}"', xml)

    def test_a_sheet_without_a_heading_is_named_in_the_apps_language(self):
        with patch.object(writer, 'earendel_english', lambda: True):
            english = sheet_xml(writer.prepare('a.xlsx', 'a,b\n1,2\n')[1])['xl/workbook.xml']
        with patch.object(writer, 'earendel_english', lambda: False):
            italian = sheet_xml(writer.prepare('a.xlsx', 'a,b\n1,2\n')[1])['xl/workbook.xml']
        self.assertIn('<sheet name="Sheet1"', english)
        self.assertIn('<sheet name="Foglio1"', italian)

    @unittest.skipUnless(importlib.util.find_spec('openpyxl'), "the bundle's openpyxl")
    def test_openpyxl_reads_types_formulas_styles_and_sheets(self):
        import openpyxl
        import warnings
        with warnings.catch_warnings():
            warnings.simplefilter('error')
            book = openpyxl.load_workbook(io.BytesIO(writer.prepare('budget.xlsx', BUDGET)[1]))
        first, second = book.worksheets
        self.assertEqual(book.sheetnames, ['Monthly Budget — Illustrative', 'Rates'])
        self.assertEqual(first['B2'].value, 1500)
        self.assertEqual(first['B4'].value, '=SUM(B2:B3)')
        self.assertTrue(first['A1'].font.b)
        self.assertTrue(first['A4'].font.b)
        self.assertEqual(first.freeze_panes, 'A2')
        self.assertGreater(first.column_dimensions['A'].width, 10)
        self.assertEqual(second['B2'].number_format, '0%')
        self.assertIn('€', second['C2'].number_format)
        self.assertIn('$', second['C3'].number_format)
        self.assertEqual(str(second['D2'].value)[:10], '2026-12-31')
        self.assertEqual(second['E2'].value, '00123')
        values = openpyxl.load_workbook(io.BytesIO(writer.prepare('budget.xlsx', BUDGET)[1]), data_only=True)
        self.assertEqual(values.worksheets[0]['E4'].value, 6170.5, 'a cached value for viewers that do not compute')


class DocxTests(unittest.TestCase):
    """Word gets what the PDF gets (live 2026-11-30, item 3: one style, a bold title, nothing else)."""

    def parts(self):
        with zipfile.ZipFile(io.BytesIO(writer.prepare('invoice.docx', INVOICE)[1])) as archive:
            return {name: archive.read(name).decode() for name in archive.namelist()}

    def test_the_xml_has_heading_styles_lists_a_table_and_a_page_break(self):
        parts = self.parts()
        document = parts['word/document.xml']
        self.assertIn('<w:pStyle w:val="Heading1"/>', document)
        self.assertIn('w:styleId="Heading1"', parts['word/styles.xml'])
        self.assertIn('<w:numPr>', document)
        self.assertIn('<w:abstractNum ', parts['word/numbering.xml'])
        self.assertEqual(document.count('<w:tbl>'), 1)
        self.assertIn('<w:br w:type="page"/>', document)
        self.assertIn('<w:hyperlink r:id=', document)
        self.assertIn('https://example.com/terms', parts['word/_rels/document.xml.rels'])

    @unittest.skipUnless(importlib.util.find_spec('docx'), "the bundle's python-docx")
    def test_python_docx_reads_styles_runs_lists_and_the_table(self):
        import docx
        document = docx.Document(io.BytesIO(writer.prepare('invoice.docx', INVOICE)[1]))
        styles = {p.text: p.style.name for p in document.paragraphs if p.text}
        self.assertEqual(styles['Invoice'], 'Heading 1')
        self.assertEqual(styles['Second page'], 'Heading 1')
        runs = {r.text: r for p in document.paragraphs for r in p.runs}
        self.assertTrue(runs['Total due: EUR 524.60'].bold)
        self.assertFalse(runs['Subtotal: EUR 430.00'].bold)
        lines = next(p for p in document.paragraphs if p.text.startswith('Subtotal'))
        self.assertEqual(lines.text.split('\n'), ['Subtotal: EUR 430.00', 'VAT (22%): EUR 94.60', 'Total due: EUR 524.60'],
                         'the lines the model wrote stay lines')
        thanks = next(p for p in document.paragraphs if p.text.startswith('Thank you'))
        self.assertTrue(thanks.runs[0].italic)
        items = [p for p in document.paragraphs if p.text in ('First step', 'Second step', 'a nested point', 'a bullet')]
        self.assertEqual(len(items), 4)
        self.assertTrue(all(p._p.pPr.numPr is not None for p in items), 'real Word lists')
        self.assertEqual(items[2]._p.pPr.numPr.ilvl.val, 1, 'the nested point is one level in')
        numbering = document.part.numbering_part.element.xml
        self.assertRegex(numbering, r'w:ilvl="1">\s*<w:start w:val="1"/>\s*<w:numFmt w:val="bullet"/>',
                         'a bullet under a numbered step stays a bullet')
        self.assertIn('<w:tblBorders>', document.tables[0]._tbl.tblPr.xml)
        table = document.tables[0]
        self.assertEqual(len(table.rows), 3)
        self.assertEqual([c.text for c in table.rows[0].cells], ['Description', 'Hours', 'Rate (EUR/h)', 'Amount (EUR)'])
        self.assertTrue(all(r.bold for c in table.rows[0].cells for p in c.paragraphs for r in p.runs))
        self.assertEqual(table.rows[1].cells[3].paragraphs[0].alignment, 2, 'numbers right-aligned')
        code = next(p for p in document.paragraphs if 'let total' in p.text)
        self.assertEqual((code.style.name, code.style.font.name), ('Code', 'Courier New'))


class ResultTests(unittest.IsolatedAsyncioTestCase):
    async def asyncSetUp(self):
        writer.WRITTEN.clear()
        writer.IN_FLIGHT.clear()

    async def test_the_result_says_the_file_exists_and_gives_its_link(self):
        events = []
        async def store(name, data, user):
            return 'abc-123'
        async def emit(event):
            events.append(event)
        with patch.object(writer, 'store', store):
            result = json.loads(await writer.Tools().write_file(
                'Earendel.pdf', DECK, __user__={'id': 'user'}, __metadata__={'message_id': 'reply'},
                __event_emitter__=emit))
        self.assertTrue(result['ok'])
        self.assertEqual(result['link'], '/api/v1/files/abc-123/content')
        self.assertIn('[Earendel.pdf](/api/v1/files/abc-123/content)', result['note'])
        self.assertIn('write_file', result['note'], 'it tells the model not to call the tool again')
        self.assertEqual(events[0]['data']['files'][0]['id'], 'abc-123')

    async def test_an_unavailable_format_answers_the_model_plainly(self):
        with patch.dict(sys.modules, {'pptx': None}):
            result = await writer.Tools().write_file('deck.pptx', DECK, __user__={'id': 'user'},
                                                     __metadata__={'message_id': 'reply'})
        self.assertIn('PDF', result)
        self.assertIn('PowerPoint', result)


class FormatRefusalTests(unittest.IsolatedAsyncioTestCase):
    async def test_a_binary_format_is_a_final_refusal_the_host_can_show(self):
        writer.WRITTEN.clear()
        writer.IN_FLIGHT.clear()
        result = json.loads(await writer.Tools().write_file('library.sqlite', 'CREATE TABLE books (id INTEGER);',
                                                            __user__={'id': 'user'}, __metadata__={'message_id': 'reply'}))
        self.assertEqual((result['ok'], result['operation'], result['refused']), (False, 'write_file', 'format'))
        self.assertIn('.sqlite', result['message'])
        self.assertIn('EPUB', result['message'])


class ReplaceTests(unittest.IsolatedAsyncioTestCase):
    """Live 2026-11-30 (item 2): «make the total bold and add VAT at 22%» produced a second invoice.pdf beside
    the first. The same name written again in the same chat replaces the file the tool made: one file."""

    async def asyncSetUp(self):
        writer.WRITTEN.clear()
        writer.IN_FLIGHT.clear()

    async def write(self, message, content, emitted):
        async def emit(event):
            emitted.append(event)
        return json.loads(await writer.Tools().write_file(
            'invoice.pdf', content, __user__={'id': 'user'}, __event_emitter__=emit,
            __metadata__={'chat_id': 'chat-1', 'message_id': message}))

    async def test_the_same_name_in_the_same_chat_replaces_the_earlier_file(self):
        stored, replaced, asked, emitted = [], [], [], []
        async def store(name, data, user):
            stored.append(data)
            return 'first-id'
        async def earlier(chat_id, user_id, name):
            asked.append((chat_id, user_id, name))
            return 'first-id' if stored else None
        async def replace(file_id, name, data):
            replaced.append((file_id, name, data))
            return file_id
        with patch.object(writer, 'store', store), patch.object(writer, 'earlier_file', earlier), \
                patch.object(writer, 'replace', replace):
            first = await self.write('answer-1', '# Invoice\n\nTotal due: EUR 240', emitted)
            second = await self.write('answer-2', '# Invoice\n\n**Total due: EUR 292.80**', emitted)
        self.assertNotIn('replaced', first)
        self.assertEqual(len(stored), 1, 'no second file is stored')
        self.assertEqual([(f, n) for f, n, _d in replaced], [('first-id', 'invoice.pdf')])
        self.assertTrue(replaced[0][2].startswith(b'%PDF'))
        self.assertEqual(asked[-1], ('chat-1', 'user', 'invoice.pdf'))
        self.assertTrue(second['replaced'])
        self.assertEqual(second['file']['id'], 'first-id')
        self.assertIn('replaced', second['note'] if writer.earendel_english() else writer.ENGLISH[writer.REPLACED_NOTE])
        self.assertIn('[invoice.pdf](/api/v1/files/first-id/content)', second['note'])
        self.assertEqual([e['data']['files'][0]['id'] for e in emitted], ['first-id', 'first-id'],
                         'the latest answer shows the one file')

    async def test_only_a_file_this_tool_wrote_in_this_chat_for_this_person_is_found(self):
        from types import ModuleType, SimpleNamespace
        history = {'messages': {
            'u1': {'role': 'user', 'timestamp': 1, 'files': [{'type': 'file', 'id': 'upload', 'name': 'invoice.pdf'}]},
            'a1': {'role': 'assistant', 'timestamp': 2, 'files': [{'type': 'file', 'id': 'made-1', 'name': 'invoice.pdf'}]},
            'a2': {'role': 'assistant', 'timestamp': 3, 'files': [{'type': 'file', 'id': 'other', 'name': 'notes.pdf'},
                                                                  {'type': 'file', 'id': 'image', 'name': 'invoice.pdf'}]}}}
        files = {'upload': SimpleNamespace(user_id='user', meta={'name': 'invoice.pdf'}),
                 'made-1': SimpleNamespace(user_id='user', meta={writer.WRITTEN_MARK: True}),
                 'image': SimpleNamespace(user_id='user', meta={}),
                 'other': SimpleNamespace(user_id='user', meta={writer.WRITTEN_MARK: True})}
        chats = ModuleType('open_webui.models.chats')
        async def get_chat(chat_id):
            return SimpleNamespace(user_id='user', chat={'history': history}) if chat_id == 'chat-1' else None
        chats.Chats = SimpleNamespace(get_chat_by_id=get_chat)
        models = ModuleType('open_webui.models.files')
        async def get_file(file_id):
            return files.get(file_id)
        models.Files = SimpleNamespace(get_file_by_id=get_file)
        with patch.dict(sys.modules, {'open_webui': ModuleType('open_webui'), 'open_webui.models': ModuleType('open_webui.models'),
                                      'open_webui.models.chats': chats, 'open_webui.models.files': models}):
            self.assertEqual(await writer.earlier_file('chat-1', 'user', 'invoice.pdf'), 'made-1')
            self.assertIsNone(await writer.earlier_file('chat-2', 'user', 'invoice.pdf'), 'another chat')
            self.assertIsNone(await writer.earlier_file('chat-1', 'someone-else', 'invoice.pdf'), 'another person')
            self.assertIsNone(await writer.earlier_file('chat-1', 'user', 'budget.xlsx'))
            files['made-1'].meta = {}
            self.assertIsNone(await writer.earlier_file('chat-1', 'user', 'invoice.pdf'),
                              'a file the tool did not write (an upload, an image) is never replaced')

    async def test_without_open_webui_nothing_is_found(self):
        with patch.dict(sys.modules, {'open_webui': None}):
            self.assertIsNone(await writer.earlier_file('chat-1', 'user', 'invoice.pdf'))


if __name__ == '__main__': unittest.main()
