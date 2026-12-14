//! The Markdown the model writes for a file, read as `write_file_tool.py` reads it: blocks for the
//! simple writers (`md_blocks`, `md_rows`), inline runs (`md_runs`) and the document model of PDF,
//! Word and EPUB (`md_document`). Regular expressions with Python's semantics (pycompat::re).

use pycompat::pyre;

/// A new page (or slide) only where the model asks for one with a line of its own; a --- line is a rule.
fn page_break(bare: &str) -> bool {
    pyre!(r"\[\s*page\s*break\s*\]", pycompat::re::I).is_fullmatch(bare)
}

/// Markdown's inline marks taken away: **bold**, __bold__, `code`, [text](link), ![alt](image).
pub fn inline(text: &str) -> String {
    let text = pyre!(r"!\[([^\]]*)\]\([^)]*\)").sub(r"\1", text, 0);
    let text = pyre!(r"\[([^\]]+)\]\(([^)]+)\)").sub(r"\1 (\2)", &text, 0);
    let text = pyre!(r"(\*\*|__)(.+?)\1").sub(r"\2", &text, 0);
    let mut text = pyre!(r"(?<![\w*])\*(?=\S)(.+?)(?<=\S)\*(?![\w*])").sub(r"\1", &text, 0);
    // Arrows and ticks have no glyph in the PDF's WinAnsi fonts.
    for (sign, plain) in [("→", "->"), ("←", "<-"), ("⇒", "=>"), ("✓", "v"), ("✔", "v"), ("✗", "x")] {
        text = text.replace(sign, plain);
    }
    text.replace('`', "")
}

#[derive(Clone, Debug, PartialEq)]
pub enum Block {
    H(u8, String),
    Item(String),
    Row(Vec<String>),
    Break,
    Rule,
    Text(String),
}

/// The content as blocks; the model writes Markdown or plain text, both read the same way.
pub fn md_blocks(text: &str) -> Vec<Block> {
    let mut blocks = Vec::new();
    for raw in text.replace("\r\n", "\n").split('\n') {
        let line = raw.trim_end();
        let bare = line.trim();
        if page_break(bare) {
            blocks.push(Block::Break);
            continue;
        }
        if pyre!(r"-{3,}|\*{3,}|_{3,}").is_fullmatch(bare) {
            blocks.push(Block::Rule);
            continue;
        }
        if let Some(h) = pyre!(r"(#{1,6})\s+(.*)").match_(bare) {
            let level = h.group(1).unwrap_or("").len().min(3) as u8;
            blocks.push(Block::H(level, inline(h.group(2).unwrap_or("").trim_end_matches('#').trim())));
            continue;
        }
        if bare.chars().count() > 1 && bare.starts_with('|') && bare.ends_with('|') {
            let cells: Vec<&str> = bare[1..bare.len() - 1].split('|').map(str::trim).collect();
            if !cells.iter().all(|c| pyre!(r":?-{2,}:?").is_fullmatch(c)) {
                blocks.push(Block::Row(cells.iter().map(|c| inline(c)).collect()));
            }
            continue;
        }
        if let Some(item) = pyre!(r"([-*+])\s+(.*)").match_(bare) {
            blocks.push(Block::Item(format!("\u{2022} {}", inline(item.group(2).unwrap_or("")))));
            continue;
        }
        blocks.push(Block::Text(if bare.is_empty() { String::new() } else { inline(line) }));
    }
    blocks
}

/// The rows of the Markdown tables in the content (header included), or none.
pub fn md_rows(text: &str) -> Vec<Vec<String>> {
    md_blocks(text)
        .into_iter()
        .filter_map(|b| match b {
            Block::Row(cells) => Some(cells),
            _ => None,
        })
        .collect()
}

/// A piece of inline text with its marks.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Run {
    pub text: String,
    pub bold: bool,
    pub italic: bool,
    pub code: bool,
    pub link: Option<String>,
}

fn run(text: &str, bold: bool, italic: bool, code: bool, link: Option<&str>) -> Run {
    Run { text: text.to_string(), bold, italic, code, link: link.map(str::to_string) }
}

/// `text` as runs, the marks taken away; nested marks add up.
pub fn md_runs(text: &str) -> Vec<Run> {
    runs_with(text, false, false, None)
}

fn runs_with(text: &str, bold: bool, italic: bool, link: Option<&str>) -> Vec<Run> {
    let inline_re = pyre!(concat!(
        r"!\[(?P<alt>[^\]]*)\]\([^)]*\)",
        r"|\[(?P<label>[^\]]+)\]\((?P<url>[^)\s]+)\)",
        r"|`(?P<code>[^`]+)`",
        r"|\*\*(?P<b1>.+?)\*\*|(?<!\w)__(?P<b2>.+?)__(?!\w)",
        r"|(?<![\w*])\*(?=\S)(?P<i1>.+?)(?<=\S)\*(?![\w*])|(?<![\w_])_(?=\S)(?P<i2>.+?)(?<=\S)_(?![\w_])"
    ));
    let mut runs = Vec::new();
    let mut at = 0;
    for m in inline_re.finditer(text) {
        if m.start() > at {
            runs.push(run(&text[at..m.start()], bold, italic, false, link));
        }
        if let Some(alt) = m.name("alt") {
            if !alt.is_empty() {
                runs.push(run(alt, bold, italic, false, link));
            }
        } else if let Some(label) = m.name("label") {
            runs.extend(runs_with(label, bold, italic, m.name("url")));
        } else if let Some(code) = m.name("code") {
            runs.push(run(code, bold, italic, true, link));
        } else if let Some(b) = m.name("b1").or(m.name("b2")) {
            runs.extend(runs_with(b, true, italic, link));
        } else if let Some(i) = m.name("i1").or(m.name("i2")) {
            runs.extend(runs_with(i, bold, true, link));
        }
        at = m.end();
    }
    if at < text.len() {
        runs.push(run(&text[at..], bold, italic, false, link));
    }
    runs.retain(|r| !r.text.is_empty());
    runs
}

pub fn plain(runs: &[Run]) -> String {
    runs.iter().map(|r| r.text.as_str()).collect()
}

/// Column alignment from a Markdown separator row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Align {
    L,
    R,
    C,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Doc {
    Heading(usize, Vec<Run>),
    /// A paragraph whose line breaks are kept.
    Lines(Vec<Vec<Run>>),
    /// (depth 0|1, label of a numbered item, runs).
    Item(usize, Option<String>, Vec<Run>),
    /// Rows of Markdown cell text, aligns per column when the separator row gives them.
    Table(Vec<Vec<String>>, Option<Vec<Option<Align>>>),
    Code(String),
    Rule,
    Break,
}

/// The content as a document for PDF, Word and EPUB.
pub fn md_document(text: &str) -> Vec<Doc> {
    let text = text.replace("\r\n", "\n");
    let lines: Vec<&str> = text.split('\n').collect();
    let mut blocks = Vec::new();
    let mut para: Vec<Vec<Run>> = Vec::new();
    let close = |para: &mut Vec<Vec<Run>>, blocks: &mut Vec<Doc>| {
        if !para.is_empty() {
            blocks.push(Doc::Lines(std::mem::take(para)));
        }
    };
    let table_row = |s: &str| pyre!(r"\|.*\|").is_fullmatch(s) && s.chars().count() > 1;
    let mut index = 0;
    while index < lines.len() {
        let raw = lines[index].trim_end();
        let bare = raw.trim();
        index += 1;
        if let Some(fence) = pyre!(r"(```|~~~)").match_(bare) {
            let fence = fence.group(1).unwrap_or("```").to_string();
            close(&mut para, &mut blocks);
            let mut code = Vec::new();
            while index < lines.len() && !lines[index].trim().starts_with(&fence) {
                code.push(lines[index].trim_end());
                index += 1;
            }
            index += 1;
            blocks.push(Doc::Code(code.join("\n")));
            continue;
        }
        if bare.is_empty() {
            close(&mut para, &mut blocks);
            continue;
        }
        if page_break(bare) {
            close(&mut para, &mut blocks);
            blocks.push(Doc::Break);
            continue;
        }
        if pyre!(r"(-\s*){3,}|(\*\s*){3,}|(_\s*){3,}").is_fullmatch(bare) {
            close(&mut para, &mut blocks);
            blocks.push(Doc::Rule);
            continue;
        }
        if let Some(h) = pyre!(r"(#{1,6})\s+(.*)").match_(bare) {
            close(&mut para, &mut blocks);
            blocks.push(Doc::Heading(h.group(1).unwrap_or("").len(), md_runs(h.group(2).unwrap_or("").trim_end_matches('#').trim())));
            continue;
        }
        if table_row(bare) {
            close(&mut para, &mut blocks);
            let mut rows = Vec::new();
            let mut aligns = None;
            index -= 1;
            while index < lines.len() && table_row(lines[index].trim()) {
                let row = lines[index].trim();
                let inner = &row[1..row.len() - 1];
                let cells: Vec<String> = pyre!(r"(?<!\\)\|").split_str(inner, 0).iter().map(|c| c.trim().to_string()).collect();
                index += 1;
                if cells.iter().all(|c| pyre!(r":?-{1,}:?").is_fullmatch(c)) && cells.iter().any(|c| c.contains('-')) {
                    aligns = Some(
                        cells
                            .iter()
                            .map(|c| match (c.starts_with(':'), c.ends_with(':')) {
                                (true, true) => Some(Align::C),
                                (false, true) => Some(Align::R),
                                (true, false) => Some(Align::L),
                                _ => None,
                            })
                            .collect(),
                    );
                    continue;
                }
                rows.push(cells.iter().map(|c| c.replace("\\|", "|")).collect());
            }
            if !rows.is_empty() {
                blocks.push(Doc::Table(rows, aligns));
            }
            continue;
        }
        if let Some(item) = pyre!(r"([ \t]*)([-*+]|\d{1,3}[.)])\s+(.*)").match_(raw) {
            close(&mut para, &mut blocks);
            let depth = item.group(1).unwrap_or("").replace('\t', "    ").len();
            let marker = item.group(2).unwrap_or("");
            let label = (!matches!(marker, "-" | "*" | "+")).then(|| marker.to_string());
            blocks.push(Doc::Item(usize::from(depth >= 2), label, md_runs(item.group(3).unwrap_or("").trim())));
            continue;
        }
        para.push(md_runs(bare));
    }
    close(&mut para, &mut blocks);
    blocks
}

/// A table cell that is an amount, a count or a percentage (right-aligned in a table).
pub fn numeric(text: &str) -> bool {
    let text = text.trim();
    !text.is_empty()
        && pyre!(r"[-+(]?\s*(?:[€$£]|EUR|USD|GBP|CHF)?\s*[-+]?\d[\d.,'  ]*\s*(?:%|[€$£]|EUR|USD|GBP|CHF)?\)?", pycompat::re::I).is_fullmatch(text)
        && text.chars().any(|c| c.is_ascii_digit())
}

/// Each column's alignment: the separator row's when it gives one, right for numbers.
pub fn column_aligns(rows: &[Vec<String>], aligns: Option<&[Option<Align>]>) -> Vec<Align> {
    let width = rows.iter().map(Vec::len).max().unwrap_or(0);
    (0..width)
        .map(|column| {
            if let Some(given) = aligns.and_then(|a| a.get(column).copied().flatten()) {
                return given;
            }
            let values: Vec<String> = rows[1..]
                .iter()
                .filter(|row| column < row.len() && !row[column].trim().is_empty())
                .map(|row| plain(&md_runs(&row[column])))
                .collect();
            if !values.is_empty() && values.iter().all(|v| numeric(v)) {
                Align::R
            } else {
                Align::L
            }
        })
        .collect()
}
