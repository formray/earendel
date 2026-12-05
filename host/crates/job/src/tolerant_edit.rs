//! Where an `apply_edit` lands when its `old` is not a literal fragment of the file.
//!
//! Local models copy a file's lines with small differences: trailing spaces dropped, a tab
//! written as spaces, the whole block indented one level less, typographic quotes or a CRLF file
//! read as LF (collaudo 2026-11-26: Gemma 4 26B sent one edit nine times at ~40 s each). The
//! exact match is always tried first and always wins. Past it, `old` is matched against whole
//! lines of the file, in this order, and taken only when it is found exactly once:
//!
//! 1. lines equal once trailing whitespace and typographic punctuation are normalised;
//! 2. lines equal once their leading whitespace is also set aside, when the file's indentation
//!    differs from `old`'s by one constant amount on every non-blank line; `new` is then
//!    re-indented by that amount, so the block keeps the file's indentation.
//!
//! No similarity ratio is ever used: an edit in the wrong place costs more than a refusal.

/// A tolerant hit: the file's own text to replace, and what goes in its place.
#[derive(Debug, Clone, PartialEq)]
pub struct Located {
    /// The exact text of the file that `old` stood for (a literal fragment, found once).
    pub old: String,
    /// `new`, adapted to the file (indentation, line endings).
    pub new: String,
    /// `whitespace` or `indentation`: which rule placed it.
    pub rule: &'static str,
    /// 1-based line of the file where the replaced text starts.
    pub line: usize,
}

/// Why a tolerant match was refused.
#[derive(Debug, Clone, PartialEq)]
pub enum Miss {
    /// No rule placed `old`.
    NotFound,
    /// A rule placed `old` at several lines (1-based): the edit is refused, never guessed.
    Ambiguous(Vec<usize>),
}

/// Typographic punctuation a model may write for the ASCII the file has, and the reverse.
fn plain(c: char) -> char {
    match c {
        '\u{2018}' | '\u{2019}' | '\u{201A}' | '\u{201B}' => '\'',
        '\u{201C}' | '\u{201D}' | '\u{201E}' | '\u{201F}' => '"',
        '\u{2010}' | '\u{2011}' | '\u{2012}' | '\u{2013}' | '\u{2014}' | '\u{2212}' => '-',
        '\u{00A0}' | '\u{2007}' | '\u{202F}' => ' ',
        _ => c,
    }
}

fn normal(line: &str) -> String {
    line.trim_end().chars().map(plain).collect()
}

/// A file's lines with the byte offset where each starts and where its text ends (before `\r\n`/`\n`).
fn lines_with_spans(text: &str) -> Vec<(usize, usize)> {
    let mut spans = Vec::new();
    let mut start = 0;
    for (i, b) in text.bytes().enumerate() {
        if b == b'\n' {
            let end = if i > start && text.as_bytes()[i - 1] == b'\r' { i - 1 } else { i };
            spans.push((start, end));
            start = i + 1;
        }
    }
    if start < text.len() {
        spans.push((start, text.len()));
    }
    spans
}

fn indent_of(line: &str) -> &str {
    &line[..line.len() - line.trim_start().len()]
}

/// `old` and `new` split into lines, with the blank lines around `old` set aside (they are the
/// model's framing, not part of what it quoted) and the same number taken off `new`.
fn framed<'a>(old: &'a str, new: &'a str) -> (Vec<&'a str>, String) {
    let old_lines: Vec<&str> = old.split('\n').map(|l| l.strip_suffix('\r').unwrap_or(l)).collect();
    let lead = old_lines.iter().take_while(|l| l.trim().is_empty()).count();
    let trail = old_lines.iter().rev().take_while(|l| l.trim().is_empty()).count();
    if lead >= old_lines.len() {
        return (Vec::new(), new.to_string());
    }
    let kept = old_lines[lead..old_lines.len() - trail].to_vec();
    let mut new_lines: Vec<&str> = new.split('\n').map(|l| l.strip_suffix('\r').unwrap_or(l)).collect();
    let new_lead = new_lines.iter().take_while(|l| l.trim().is_empty()).count().min(lead);
    new_lines.drain(..new_lead);
    let new_trail = new_lines.iter().rev().take_while(|l| l.trim().is_empty()).count().min(trail);
    new_lines.truncate(new_lines.len() - new_trail);
    (kept, new_lines.join("\n"))
}

/// The constant indentation change from `old`'s lines to the file's, when there is one: `Some((add,
/// remove))` where the file's indent of each non-blank line is `add` + (old's indent less `remove`).
fn indent_shift<'a>(file: &[&'a str], old: &[&str]) -> Option<(&'a str, usize)> {
    let mut shift: Option<(&str, usize)> = None;
    for (f, o) in file.iter().zip(old) {
        if o.trim().is_empty() && f.trim().is_empty() {
            continue;
        }
        let (fi, oi) = (indent_of(f), indent_of(o));
        let this = if fi.len() >= oi.len() && fi.ends_with(oi) {
            (&fi[..fi.len() - oi.len()], 0)
        } else if oi.len() > fi.len() && oi.ends_with(fi) {
            ("", oi.len() - fi.len())
        } else {
            return None;
        };
        match shift {
            None => shift = Some(this),
            Some(s) if s == this => {}
            Some(_) => return None,
        }
    }
    shift
}

fn reindent(new: &str, add: &str, remove: usize) -> Option<String> {
    let mut out = Vec::new();
    for line in new.split('\n') {
        if line.trim().is_empty() {
            out.push(line.to_string());
            continue;
        }
        // A wider space (U+00A0 and the like) cannot be cut in half: such a line refuses the edit.
        let indent = indent_of(line);
        if indent.len() < remove || !indent.is_char_boundary(remove) {
            return None;
        }
        out.push(format!("{add}{}", &line[remove..]));
    }
    Some(out.join("\n"))
}

/// Where `old` goes in `text` when it is not a literal fragment of it (the caller tries the
/// literal match first; this is only its fallback).
pub fn locate(text: &str, old: &str, new: &str) -> Result<Located, Miss> {
    let (want, new_framed) = framed(old, new);
    if want.is_empty() {
        return Err(Miss::NotFound);
    }
    let spans = lines_with_spans(text);
    let lines: Vec<&str> = spans.iter().map(|&(a, b)| &text[a..b]).collect();
    if lines.len() < want.len() {
        return Err(Miss::NotFound);
    }
    let crlf = text.contains("\r\n");
    let starts = 0..=lines.len() - want.len();
    let want_norm: Vec<String> = want.iter().map(|l| normal(l)).collect();
    let want_trim: Vec<String> = want.iter().map(|l| normal(l).trim_start().to_string()).collect();

    let finish = |at: usize, replacement: String, rule: &'static str| {
        let (from, to) = (spans[at].0, spans[at + want.len() - 1].1);
        let replacement = if crlf { replacement.replace("\r\n", "\n").replace('\n', "\r\n") } else { replacement };
        Located { old: text[from..to].to_string(), new: replacement, rule, line: at + 1 }
    };

    let exact: Vec<usize> = starts.clone().filter(|&i| (0..want.len()).all(|k| normal(lines[i + k]) == want_norm[k])).collect();
    match exact.as_slice() {
        [at] => return Ok(finish(*at, new_framed, "whitespace")),
        [] => {}
        many => return Err(Miss::Ambiguous(many.iter().map(|i| i + 1).collect())),
    }

    let mut placed: Vec<(usize, String)> = Vec::new();
    for i in starts {
        if !(0..want.len()).all(|k| normal(lines[i + k]).trim_start() == want_trim[k]) {
            continue;
        }
        let Some((add, remove)) = indent_shift(&lines[i..i + want.len()], &want) else { continue };
        if let Some(reindented) = reindent(&new_framed, add, remove) {
            placed.push((i, reindented));
        }
    }
    match placed.len() {
        0 => Err(Miss::NotFound),
        1 => {
            let (at, replacement) = placed.remove(0);
            Ok(finish(at, replacement, "indentation"))
        }
        _ => Err(Miss::Ambiguous(placed.iter().map(|(i, _)| i + 1).collect())),
    }
}

/// The lines of `text` numbered as `read_file` would show them, `from` (1-based) for `count` lines:
/// what a failed edit shows, so the model quotes the file as it is now.
pub fn numbered(text: &str, from: usize, count: usize) -> String {
    text.lines()
        .enumerate()
        .skip(from.saturating_sub(1))
        .take(count)
        .map(|(i, l)| format!("{:>5}| {l}", i + 1))
        .collect::<Vec<_>>()
        .join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn apply(text: &str, old: &str, new: &str) -> Result<String, Miss> {
        assert!(!text.contains(old), "the exact match is the caller's: {old:?}");
        let hit = locate(text, old, new)?;
        assert_eq!(text.matches(&hit.old).count(), 1, "a tolerant hit names a literal fragment found once");
        Ok(text.replacen(&hit.old, &hit.new, 1))
    }

    #[test]
    fn trailing_spaces_and_typographic_quotes_still_place_the_edit() {
        let file = "def greet(name):  \n    print('hi', name)\n    return name\n";
        let out = apply(file, "def greet(name):\n    print(\u{2018}hi\u{2019}, name)", "def greet(name):\n    print('hello', name)").unwrap();
        assert_eq!(out, "def greet(name):\n    print('hello', name)\n    return name\n");
    }

    #[test]
    fn a_block_quoted_at_the_wrong_indentation_keeps_the_files_indentation() {
        let file = "class A:\n    def f(self):\n        x = 1\n        return x\n";
        let out = apply(file, "def f(self):\n    x = 1\n    return x", "def f(self):\n    x = 2\n    if x:\n        return x").unwrap();
        assert_eq!(out, "class A:\n    def f(self):\n        x = 2\n        if x:\n            return x\n");
        let hit = locate(file, "def f(self):\n    x = 1", "").unwrap();
        assert_eq!((hit.rule, hit.line), ("indentation", 2));
    }

    #[test]
    fn a_block_quoted_with_more_indentation_than_the_file_is_unindented() {
        let file = "fn main() {\n    let a = 1;\n}\n";
        let out = apply(file, "        let a = 1;", "        let a = 2;\n        let b = a;").unwrap();
        assert_eq!(out, "fn main() {\n    let a = 2;\n    let b = a;\n}\n");
    }

    #[test]
    fn blank_lines_around_old_are_framing_not_text() {
        let file = "a = 1\nb = 2\nc = 3\n";
        let out = apply(file, "\nb = 2  \n\n", "\nb = 20\n\n").unwrap();
        assert_eq!(out, "a = 1\nb = 20\nc = 3\n");
    }

    #[test]
    fn a_crlf_file_keeps_its_line_endings() {
        let file = "one\r\ntwo  \r\nthree\r\n";
        let out = apply(file, "two\nthree", "2\n3").unwrap();
        assert_eq!(out, "one\r\n2\r\n3\r\n");
    }

    #[test]
    fn two_places_are_refused_with_their_lines() {
        let file = "if a:\n    x = 1\nif b:\n        x = 1\n";
        assert_eq!(locate(file, "x = 1  ", "x = 2"), Err(Miss::Ambiguous(vec![2, 4])));
        let file = "x = 1 \ny = 2\nx = 1\t\n";
        assert_eq!(locate(file, "x = 1", "x = 2"), Err(Miss::Ambiguous(vec![1, 3])));
    }

    #[test]
    fn uneven_indentation_or_other_words_are_not_guessed() {
        let file = "def f():\n    a = 1\n        b = 2\n";
        // old's lines shifted by different amounts: not one block moved, refused.
        assert_eq!(locate(file, "a = 1\nb = 2", "a = 3"), Err(Miss::NotFound));
        // A word differs: never a similarity match.
        assert_eq!(locate(file, "    a = 2", "a = 3"), Err(Miss::NotFound));
        // A fragment of a line is the exact match's job only.
        assert_eq!(locate(file, "a =", "a :="), Err(Miss::NotFound));
    }

    #[test]
    fn a_new_line_indented_with_a_wide_space_is_refused_not_cut() {
        // `new` indented with U+00A0 (two bytes) while one byte of indentation comes off.
        assert_eq!(locate("x = 1\n", " x = 1", "\u{a0}y = 2"), Err(Miss::NotFound));
    }

    #[test]
    fn numbered_lines_match_what_the_model_reads() {
        assert_eq!(numbered("a\nb\nc\n", 2, 5), "    2| b\n    3| c");
    }
}
