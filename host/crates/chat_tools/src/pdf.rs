//! PDF from the model's Markdown. Port of `pdf_plain`, `wrap_points`, `assemble` and the
//! library-free `pdf_readable` check of `scripts/write_file_tool.py`: A4 pages in Helvetica and
//! Helvetica-Bold (WinAnsi, so «—», «€» and curly quotes stay), headings in sizes, bullets, table
//! cells with aligned columns and repeated headers; a [pagebreak] line starts a new page, a rule is a gap.
//!
//! On macOS, text outside WinAnsi uses the same pagination with Core Text
//! metrics and the system's installed fallback fonts in a Quartz PDF.
//!
//! The Python tool uses fpdf2 when the bundle has it (Arial embedded, bookmarks and a
//! table of contents) and this writer otherwise; the fpdf2 layout is not ported yet.

use crate::markdown::{column_aligns, inline, md_blocks, md_document, numeric, Align, Block, Doc};
use pycompat::pyre;
use std::collections::BTreeMap;

#[cfg(target_os = "macos")]
mod native;

/// `pdf_bytes`: the plain writer (see the module's note).
pub fn pdf_bytes(text: &str) -> Vec<u8> {
    pdf_plain(text)
}

/// One character in Windows-1252, `?` when it has none (Python's `encode("cp1252", "replace")`).
pub fn cp1252(c: char) -> u8 {
    const HIGH: [(char, u8); 27] = [
        ('€', 0x80), ('‚', 0x82), ('ƒ', 0x83), ('„', 0x84), ('…', 0x85), ('†', 0x86), ('‡', 0x87), ('ˆ', 0x88), ('‰', 0x89), ('Š', 0x8A), ('‹', 0x8B), ('Œ', 0x8C),
        ('Ž', 0x8E), ('‘', 0x91), ('’', 0x92), ('“', 0x93), ('”', 0x94), ('•', 0x95), ('–', 0x96), ('—', 0x97), ('˜', 0x98), ('™', 0x99), ('š', 0x9A), ('›', 0x9B),
        ('œ', 0x9C), ('ž', 0x9E), ('Ÿ', 0x9F),
    ];
    let n = c as u32;
    if n < 0x80 || (0xA0..=0xFF).contains(&n) {
        return n as u8;
    }
    HIGH.iter().find(|(k, _)| *k == c).map_or(b'?', |(_, b)| *b)
}

fn encode(text: &str) -> Vec<u8> {
    text.chars().map(cp1252).collect()
}

/// The text inside a PDF string: WinAnsi bytes, `\`, `(` and `)` escaped.
fn escaped(text: &str) -> Vec<u8> {
    let mut out = Vec::new();
    for b in encode(text) {
        if matches!(b, b'\\' | b'(' | b')') {
            out.push(b'\\');
        }
        out.push(b);
    }
    out
}

/// About how wide `text` is in Helvetica at `size` points.
pub fn text_points(text: &str, size: f64, bold: bool) -> f64 {
    let em = |c: char| -> f64 {
        if "il.,;:!|'`()[] ".contains(c) {
            0.28
        } else if "WM@m".contains(c) {
            if "W@".contains(c) {
                0.95
            } else {
                0.84
            }
        } else if c == 'w' {
            0.73
        } else if c.is_uppercase() || "—%&".contains(c) {
            0.72
        } else {
            0.56
        }
    };
    text.chars().map(em).sum::<f64>() * size * if bold { 1.07 } else { 1.0 }
}

/// `text` cut into lines that fit `width` points.
pub fn wrap_points(text: &str, size: f64, bold: bool, width: f64) -> Vec<String> {
    if text.is_empty() {
        return vec![String::new()];
    }
    let mut lines = Vec::new();
    let mut current = String::new();
    for word in text.split(' ') {
        let mut word: Vec<char> = word.chars().collect();
        while text_points(&word.iter().collect::<String>(), size, bold) > width {
            let mut cut = word.len();
            while cut > 1 && text_points(&word[..cut].iter().collect::<String>(), size, bold) > width {
                cut -= 1;
            }
            if !current.is_empty() {
                lines.push(std::mem::take(&mut current));
            }
            lines.push(word[..cut].iter().collect());
            word = word[cut..].to_vec();
        }
        let word: String = word.into_iter().collect();
        let candidate = if current.is_empty() { word.clone() } else { format!("{current} {word}") };
        if text_points(&candidate, size, bold) <= width {
            current = candidate;
        } else {
            lines.push(std::mem::replace(&mut current, word));
        }
    }
    if !current.is_empty() || lines.is_empty() {
        lines.push(current);
    }
    lines
}

/// (font, size, leading) of a block.
fn style(block: &Block) -> (&'static str, f64, i64, bool) {
    match block {
        Block::H(1, _) => ("F2", 22.0, 30, true),
        Block::H(2, _) => ("F2", 16.0, 24, true),
        Block::H(_, _) => ("F2", 13.0, 19, true),
        _ => ("F1", 11.0, 15, false),
    }
}

// Helvetica's tabular digits and punctuation in thousandths of an em. Use conservative
// estimates for other glyphs so wrapped labels leave a gutter between columns.
fn cell_width(text: &str, size: f64, bold: bool) -> f64 {
    let advance = |c: char| match c {
        '0'..='9' | '€' | '$' | '£' => 556.,
        '.' | ',' | ' ' | '\u{a0}' | '/' => 278.,
        '(' | ')' | '-' => 333.,
        '+' | '=' | '<' | '>' => 584.,
        '%' => 889.,
        'i' | 'l' | 'I' | ':' | ';' | '!' | '|' | '\'' => 333.,
        'f' | 't' | 'r' => 390.,
        'W' | '@' | '—' | '…' => 1020.,
        'm' | 'M' => 890.,
        'w' | 'æ' | '&' => 780.,
        c if c.is_uppercase() => 780.,
        _ => 580.,
    };
    text.chars().map(advance).sum::<f64>() * size / 1000. * if bold { 1.07 } else { 1. }
}

// Split exceptionally long identifiers in one pass, rather than retrying every prefix.
fn cell_lines(text: &str, size: f64, bold: bool, width: f64) -> Vec<String> {
    let measure = |s: &str| cell_width(s, size, bold);
    let mut lines = Vec::new();
    for part in text.split('\n') {
        let mut line = String::new();
        for word in part.split_whitespace() {
            let word_width = measure(word);
            if !line.is_empty() {
                if measure(&line) + measure(" ") + word_width > width {
                    lines.push(std::mem::take(&mut line));
                } else {
                    line.push(' ');
                }
            }
            if word_width <= width {
                line.push_str(word);
            } else {
                let mut used = 0.;
                for c in word.chars() {
                    let advance = measure(c.encode_utf8(&mut [0; 4]));
                    if used + advance > width {
                        lines.push(std::mem::take(&mut line));
                        used = 0.;
                    }
                    used += advance;
                    line.push(c);
                }
            }
        }
        lines.push(line);
    }
    lines
}

// Keep pagination, column bands and the order of drawing identical between sinks.
enum Mark {
    Text { font: &'static str, size: f64, x: f64, y: i64, text: String },
    Rule { bottom: i64, header: Option<i64> },
}

#[derive(Clone, Copy)]
enum Face {
    WinAnsi,
    #[cfg(target_os = "macos")]
    Unicode,
}

impl Face {
    fn width(self, s: &str, size: f64, bold: bool) -> f64 {
        #[cfg(target_os = "macos")]
        if matches!(self, Self::Unicode) {
            if let Some(width) = native::width(s, size, bold) {
                return width;
            }
        }
        cell_width(s, size, bold)
    }

    fn lines(self, s: &str, size: f64, bold: bool, width: f64, cell: bool) -> Vec<String> {
        #[cfg(target_os = "macos")]
        if matches!(self, Self::Unicode) {
            if let Some(lines) = native::wrap(s, size, bold, width) {
                return lines;
            }
        }
        if cell || s.len() > 4096 {
            cell_lines(s, size, bold, width)
        } else {
            wrap_points(s, size, bold, width)
        }
    }
}

struct Layout {
    pages: Vec<Vec<Mark>>,
    page: Vec<Mark>,
    face: Face,
    y: i64,
}

impl Layout {
    fn new_page(&mut self) {
        if !self.page.is_empty() {
            self.pages.push(std::mem::take(&mut self.page));
        }
        self.y = 792;
    }

    fn show(&mut self, font: &'static str, size: f64, x: f64, y: i64, text: &str) {
        if !text.is_empty() {
            self.page.push(Mark::Text { font, size, x, y, text: text.to_owned() });
        }
    }

    fn table(&mut self, mut rows: Vec<Vec<String>>, given: Option<Vec<Option<Align>>>) {
        let face = self.face;
        let aligns = column_aligns(&rows, given.as_deref());
        if aligns.is_empty() {
            return;
        }
        let size = if aligns.len() > 5 { 9. } else { 10. };
        // Reserve whole amounts before distributing the rest by the space each column needs.
        let mut minimum = vec![48_f64; aligns.len()];
        let mut preferred = minimum.clone();
        for (i, row) in rows.iter_mut().enumerate() {
            for (j, cell) in row.iter_mut().enumerate() {
                *cell = inline(cell).replace("<br>", "\n").replace("<br/>", "\n").replace("<br />", "\n");
                let width = |s: &str| face.width(s, size, i == 0) + 10.;
                let full = width(cell);
                let min = if numeric(cell) {
                    full.min(240.)
                } else {
                    cell.split_whitespace().map(width).fold(0., f64::max).min(105.)
                };
                minimum[j] = minimum[j].max(min);
                preferred[j] = preferred[j].max(full.min(360.));
            }
        }
        // When the minimum widths exceed A4, repeat the identifying column in each band.
        // Every minimum is at most 240 pt so each pass can fit the key and another column.
        let mut next = 1;
        loop {
            let mut columns = vec![0];
            let mut free = 495. - minimum[0];
            while next < aligns.len() && minimum[next] <= free {
                columns.push(next);
                free -= minimum[next];
                next += 1;
            }
            let need: f64 = columns.iter().map(|&j| preferred[j] - minimum[j]).sum();
            let widths: Vec<f64> = columns.iter().map(|&j| {
                minimum[j] + if need > 0. { free * (preferred[j] - minimum[j]) / need } else { free / columns.len() as f64 }
            }).collect();
            let wrap = |row: &[String], bold| {
                columns.iter().zip(&widths).map(|(&j, w)| {
                    face.lines(row.get(j).map_or("", String::as_str), size, bold, w - 10. + 0.001, true)
                }).collect::<Vec<_>>()
            };
            let header = wrap(&rows[0], true);
            let height = |cells: &[Vec<String>]| cells.iter().map(Vec::len).max().unwrap_or(1) as i64;
            let head = height(&header);
            let draw = |out: &mut Self, cells: &[Vec<String>], bold: bool, start: i64, lines: i64| {
                let bottom = out.y - lines * 13;
                out.page.push(Mark::Rule { bottom, header: bold.then_some(lines * 13 + 6) });
                let mut x = 50.;
                for ((&j, width), cell) in columns.iter().zip(&widths).zip(cells) {
                    for (n, line) in cell.iter().skip(start as usize).take(lines as usize).enumerate() {
                        let space = (width - 10. - face.width(line, size, bold)).max(0.);
                        let offset = match aligns[j] {
                            Align::L => 0.,
                            Align::C => space / 2.,
                            Align::R => space,
                        };
                        out.show(if bold { "F2" } else { "F1" }, size, x + 5. + offset, out.y - 7 - 13 * n as i64, line);
                    }
                    x += width;
                }
                out.y = bottom - 6;
            };
            // Keep each row together whenever it fits. A taller cell flows in line slices.
            let head_height = head * 13 + 6;
            // Do not fill continuation pages with a header larger than half a page.
            let repeat = head_height <= (792 - 50) / 2;
            let mut body = rows[1..].iter().map(|row| wrap(row, false)).peekable();
            let first = body.peek().map_or(0, |row| height(row) * 13);
            let reserve = if head_height + first <= 792 - 50 { first } else { 13 };
            if self.y - head_height - reserve < 50 {
                self.new_page();
            }
            for (i, cells) in std::iter::once(header.clone()).chain(body).enumerate() {
                let total = height(&cells);
                let overhead = if i > 0 && repeat { head_height } else { 0 };
                let mut start = 0;
                while start < total {
                    let fits_fresh = total * 13 + overhead <= 792 - 50;
                    if self.y < 63 || (start == 0 && fits_fresh && self.y - total * 13 < 50) {
                        self.new_page();
                        if overhead > 0 {
                            draw(self, &header, true, 0, head);
                        }
                    }
                    let n = (total - start).min((self.y - 50) / 13);
                    draw(self, &cells, i == 0, start, n);
                    start += n;
                }
            }
            self.y -= 9;
            if next == aligns.len() {
                break;
            }
        }
    }
}

fn outside_winansi(c: char) -> bool {
    c != '?' && cp1252(c) == b'?' && !"−Δ≤≥≠≈⚠\u{fe0f}\u{202f}→←⇒✓✔✗".contains(c)
}

pub fn pdf_plain(text: &str) -> Vec<u8> {
    #[cfg(target_os = "macos")]
    if text.chars().any(outside_winansi) {
        if let Some(bytes) = native::visible(text).and_then(|visible| native::render(&layout(&visible, Face::Unicode))) {
            return bytes;
        }
    }
    // WinAnsi has no mathematical minus. Transliterate before measuring the lines:
    // replacing a sign by '?' silently changes the meaning of quantities and tables.
    let mut text = text.to_owned();
    for (symbol, ascii) in [('−', "-"), ('Δ', "Delta"), ('≤', "<="), ('≥', ">="), ('≠', "!="), ('≈', "~"), ('⚠', "[!]"), ('\u{fe0f}', ""), ('\u{202f}', " ")] {
        if text.contains(symbol) {
            text = text.replace(symbol, ascii);
        }
    }
    // Outside macOS, or if the system renderer was unavailable, leave an
    // explicit Unicode scalar instead of silently turning a name into "???".
    if text.chars().any(outside_winansi) {
        let mut visible = String::new();
        for c in text.chars() {
            if outside_winansi(c) {
                visible.push_str(&format!("[U+{:04X}]", c as u32));
            } else {
                visible.push(c);
            }
        }
        text = visible;
    }
    winansi(layout(&text, Face::WinAnsi))
}

fn layout(text: &str, face: Face) -> Vec<Vec<Mark>> {
    let mut out = Layout { pages: Vec::new(), page: Vec::new(), y: 792, face };
    let is_row = |s: &str| s.trim().starts_with('|') && s.trim().ends_with('|') && s.trim().len() > 1;
    let lines: Vec<_> = text.split('\n').collect();
    for group in lines.chunk_by(|a, b| is_row(a) == is_row(b)) {
        let section = group.join("\n");
        if is_row(group[0]) {
            for doc in md_document(&section) {
                if let Doc::Table(rows, given) = doc {
                    out.table(rows, given);
                }
            }
            continue;
        }
        for block in md_blocks(&section) {
            let (font, size, leading, heading) = style(&block);
            let value = match &block {
                Block::H(_, t) | Block::Item(t) | Block::Text(t) => t.as_str(),
                Block::Rule => "",
                Block::Break => { out.new_page(); continue; }
                Block::Row(_) => unreachable!("table groups handled above"),
            };
            if heading && !out.page.is_empty() {
                out.y -= leading / 2;
            }
            for piece in face.lines(value, size, font == "F2", 495.0, false) {
                if out.y < 50 {
                    out.new_page();
                }
                out.show(font, size, 50., out.y, &piece);
                out.y -= leading;
            }
        }
    }
    if !out.page.is_empty() || out.pages.is_empty() {
        out.pages.push(out.page);
    }
    out.pages
}

fn winansi(pages: Vec<Vec<Mark>>) -> Vec<u8> {
    let font_id = 3 + 2 * pages.len();
    let kids: Vec<String> = (0..pages.len()).map(|i| format!("{} 0 R", 3 + 2 * i)).collect();
    let mut objects: BTreeMap<usize, Vec<u8>> = BTreeMap::new();
    objects.insert(1, b"<< /Type /Catalog /Pages 2 0 R >>".to_vec());
    objects.insert(2, format!("<< /Type /Pages /Kids [{}] /Count {} >>", kids.join(" "), pages.len()).into_bytes());
    objects.insert(font_id, b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>".to_vec());
    objects.insert(font_id + 1, b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica-Bold /Encoding /WinAnsiEncoding >>".to_vec());
    for (index, page) in pages.into_iter().enumerate() {
        let mut stream = Vec::new();
        for mark in page {
            match mark {
                Mark::Text { font, size, x, y, text } => {
                    stream.extend(format!("BT /{font} {} Tf {} {y} Td (", number(size), number((x * 100.).round() / 100.)).bytes());
                    stream.extend(escaped(&text));
                    stream.extend(b") Tj ET\n");
                }
                Mark::Rule { bottom, header } => {
                    if let Some(height) = header {
                        stream.extend(format!("q 0.89 0.92 0.95 rg 50 {bottom} 495 {height} re f Q\n").bytes());
                    }
                    stream.extend(format!("q 0.78 G 0.4 w 50 {bottom} m 545 {bottom} l S Q\n").bytes());
                }
            }
        }
        let page_id = 3 + 2 * index;
        let stream_id = page_id + 1;
        let mut object = format!("<< /Length {} >>\nstream\n", stream.len()).into_bytes();
        object.extend(stream);
        object.extend(b"\nendstream");
        objects.insert(stream_id, object);
        objects.insert(
            page_id,
            format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 595 842] /Contents {stream_id} 0 R /Resources << /Font << /F1 {font_id} 0 R /F2 {} 0 R >> >> >>", font_id + 1)
                .into_bytes(),
        );
    }
    assemble(&objects)
}

/// A size as Python prints it (`11`, not `11.0`).
fn number(v: f64) -> String {
    if v.fract() == 0.0 {
        format!("{}", v as i64)
    } else {
        format!("{v}")
    }
}

pub fn assemble(objects: &BTreeMap<usize, Vec<u8>>) -> Vec<u8> {
    let mut out = b"%PDF-1.4\n".to_vec();
    let mut offsets = BTreeMap::new();
    for (number, body) in objects {
        offsets.insert(*number, out.len());
        out.extend(format!("{number} 0 obj\n").into_bytes());
        out.extend(body);
        out.extend(b"\nendobj\n");
    }
    let startxref = out.len();
    let size = objects.keys().max().copied().unwrap_or(0) + 1;
    let mut xref = format!("xref\n0 {size}\n0000000000 65535 f \n");
    for number in 1..size {
        xref.push_str(&format!("{:010} 00000 n \n", offsets.get(&number).copied().unwrap_or(0)));
    }
    out.extend(xref.into_bytes());
    out.extend(format!("trailer\n<< /Size {size} /Root 1 0 R >>\nstartxref\n{startxref}\n%%EOF\n").into_bytes());
    out
}

/// The PDF opens again: a page tree with pages and, when there was text, text shown on them (the
/// Python tool's check without pypdf).
pub fn readable(payload: &[u8], content: &str) -> bool {
    #[cfg(target_os = "macos")]
    if content.chars().any(outside_winansi) && payload.starts_with(b"%PDF-") {
        return payload.trim_ascii_end().ends_with(b"%%EOF") && native::readable(payload);
    }
    let text = String::from_utf8_lossy(payload);
    let count = pyre!(r"/Type /Pages /Kids \[[^\]]*\] /Count (\d+)").search(&text).and_then(|m| m.group(1).and_then(|n| n.parse::<usize>().ok()));
    let shown = pyre!(r"\((?:\\.|[^\\)])+\) Tj").is_search(&text);
    count.is_some_and(|n| n > 0) && text.trim_end().ends_with("%%EOF") && (shown || content.trim().is_empty())
}
