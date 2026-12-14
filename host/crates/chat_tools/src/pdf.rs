//! PDF from the model's Markdown. Port of `pdf_plain`, `wrap_points`, `assemble` and the
//! library-free `pdf_readable` check of `scripts/write_file_tool.py`: A4 pages in Helvetica and
//! Helvetica-Bold (WinAnsi, so «—», «€» and curly quotes stay), headings in sizes, bullets, table
//! rows as lines; a [pagebreak] line starts a new page, a rule is a gap.
//!
//! The Python tool uses fpdf2 when the bundle has it (Arial embedded, real tables, bookmarks and a
//! table of contents) and this writer otherwise; the fpdf2 layout is not ported yet.

use crate::markdown::{md_blocks, Block};
use pycompat::pyre;
use std::collections::BTreeMap;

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

pub fn pdf_plain(text: &str) -> Vec<u8> {
    type Line = (&'static str, f64, i64, String);
    let mut pages: Vec<Vec<Line>> = Vec::new();
    let mut page: Vec<Line> = Vec::new();
    let mut y: i64 = 792;
    for block in md_blocks(text) {
        if block == Block::Break {
            if !page.is_empty() {
                pages.push(std::mem::take(&mut page));
            }
            y = 792;
            continue;
        }
        let (font, size, leading, heading) = style(&block);
        let value = match &block {
            Block::Row(cells) => cells.join("   "),
            Block::H(_, t) | Block::Item(t) | Block::Text(t) => t.clone(),
            Block::Rule | Block::Break => String::new(),
        };
        if heading && !page.is_empty() {
            y -= leading / 2;
        }
        for piece in wrap_points(&value, size, font == "F2", 495.0) {
            if y < 50 {
                pages.push(std::mem::take(&mut page));
                y = 792;
            }
            if !piece.is_empty() {
                page.push((font, size, y, piece));
            }
            y -= leading;
        }
    }
    if !page.is_empty() || pages.is_empty() {
        pages.push(page);
    }
    let font_id = 3 + 2 * pages.len();
    let kids: Vec<String> = (0..pages.len()).map(|i| format!("{} 0 R", 3 + 2 * i)).collect();
    let mut objects: BTreeMap<usize, Vec<u8>> = BTreeMap::new();
    objects.insert(1, b"<< /Type /Catalog /Pages 2 0 R >>".to_vec());
    objects.insert(2, format!("<< /Type /Pages /Kids [{}] /Count {} >>", kids.join(" "), pages.len()).into_bytes());
    objects.insert(font_id, b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>".to_vec());
    objects.insert(font_id + 1, b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica-Bold /Encoding /WinAnsiEncoding >>".to_vec());
    for (index, lines) in pages.iter().enumerate() {
        let page_id = 3 + 2 * index;
        let stream_id = page_id + 1;
        let mut stream = Vec::new();
        for (n, (font, size, y, text)) in lines.iter().enumerate() {
            if n > 0 {
                stream.push(b'\n');
            }
            stream.extend(format!("BT /{font} {} Tf 50 {y} Td (", number(*size)).into_bytes());
            stream.extend(escaped(text));
            stream.extend(b") Tj ET");
        }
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
    let text = String::from_utf8_lossy(payload);
    let count = pyre!(r"/Type /Pages /Kids \[[^\]]*\] /Count (\d+)").search(&text).and_then(|m| m.group(1).and_then(|n| n.parse::<usize>().ok()));
    let shown = pyre!(r"\((?:\\.|[^\\)])+\) Tj").is_search(&text);
    count.is_some_and(|n| n > 0) && text.trim_end().ends_with("%%EOF") && (shown || content.trim().is_empty())
}
