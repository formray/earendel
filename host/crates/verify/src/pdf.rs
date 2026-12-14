//! `pdf_text`: validate Earendel's uncompressed PDF writer format, including xref/streams.
//!
//! Intentionally narrow: unsupported formats fail, never pass on a magic header. Any other PDF (the
//! compressed ones macOS writes) is read by the parser the app uses for attachments
//! (earendel-documents, pdf-extract) without its OCR step, which fails on a document it cannot read.
//!
//! Python matches bytes regexes here; each one is a fixed literal frame around `\d+` runs, so it is
//! scanned by hand with the same leftmost-match, greedy-digit results (bytes `\s` is ASCII
//! whitespace, `.` excludes `\n` unless `re.S`). `tests/rust_port/verify/pure_diff.py` compares
//! both on mutated documents.

use num_bigint::BigUint;

/// The `ValueError` message (`'pdf'`, `'xref'`, ...).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PdfError(pub &'static str);

fn is_space(b: u8) -> bool {
    matches!(b, b' ' | b'\t' | b'\n' | b'\r' | 0x0b | 0x0c)
}

fn digits_at(data: &[u8], at: usize) -> usize {
    data[at.min(data.len())..].iter().take_while(|b| b.is_ascii_digit()).count()
}

fn int(digits: &[u8]) -> BigUint {
    BigUint::parse_bytes(digits, 10).unwrap_or_default()
}

/// `int(digits)` as a usize offset (saturating: a larger value slices to the end anyway).
fn offset(digits: &[u8]) -> usize {
    let n = int(digits);
    usize::try_from(n).unwrap_or(usize::MAX)
}

fn find(data: &[u8], needle: &[u8], from: usize) -> Option<usize> {
    if from > data.len() {
        return None;
    }
    data[from..].windows(needle.len()).position(|w| w == needle).map(|p| p + from)
}

fn contains(data: &[u8], needle: &[u8]) -> bool {
    find(data, needle, 0).is_some()
}

/// `re.search(rb'<prefix>(\d+)<suffix>', data)`: group 1 of the leftmost match.
fn search_number<'a>(data: &'a [u8], prefix: &[u8], suffix: &[u8]) -> Option<&'a [u8]> {
    let mut from = 0;
    while let Some(at) = find(data, prefix, from) {
        let start = at + prefix.len();
        let n = digits_at(data, start);
        if n > 0 && data[start + n..].starts_with(suffix) {
            return Some(&data[start..start + n]);
        }
        from = at + 1;
    }
    None
}

/// `rb'startxref\s+(\d+)\s+%%EOF\s*$'` searched in the payload.
fn startxref(payload: &[u8]) -> Option<&[u8]> {
    let mut from = 0;
    while let Some(at) = find(payload, b"startxref", from) {
        from = at + 1;
        let mut i = at + 9;
        let ws = payload[i..].iter().take_while(|b| is_space(**b)).count();
        if ws == 0 {
            continue;
        }
        i += ws;
        let n = digits_at(payload, i);
        if n == 0 {
            continue;
        }
        let digits = &payload[i..i + n];
        i += n;
        let ws = payload[i..].iter().take_while(|b| is_space(**b)).count();
        if ws == 0 {
            continue;
        }
        i += ws;
        if !payload[i..].starts_with(b"%%EOF") {
            continue;
        }
        i += 5;
        if payload[i..].iter().all(|b| is_space(*b)) {
            return Some(digits);
        }
    }
    None
}

/// `bytes.rstrip()`.
fn rstrip(data: &[u8]) -> &[u8] {
    let end = data.iter().rposition(|b| !is_space(*b)).map(|p| p + 1).unwrap_or(0);
    &data[..end]
}

/// `rb'/Kids \[(.*?)\]'`: the shortest bracket body without a newline, leftmost.
fn kids(data: &[u8]) -> Option<&[u8]> {
    let mut from = 0;
    while let Some(at) = find(data, b"/Kids [", from) {
        from = at + 1;
        let start = at + 7;
        for (j, b) in data[start..].iter().enumerate() {
            if *b == b'\n' {
                break;
            }
            if *b == b']' {
                return Some(&data[start..start + j]);
            }
        }
    }
    None
}

/// `re.findall(rb'(\d+) 0 R', data)`.
fn references(data: &[u8]) -> Vec<BigUint> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < data.len() {
        if data[i].is_ascii_digit() {
            let n = digits_at(data, i);
            if data[i + n..].starts_with(b" 0 R") {
                out.push(int(&data[i..i + n]));
                i += n + 4;
                continue;
            }
        }
        i += 1;
    }
    out
}

/// `re.fullmatch(rb'<< /Length (\d+) >>\nstream\n(.*)\nendstream', stream, re.S)`.
fn stream_body(stream: &[u8]) -> Option<(&[u8], &[u8])> {
    let rest = stream.strip_prefix(b"<< /Length ")?;
    let n = digits_at(rest, 0);
    if n == 0 {
        return None;
    }
    let length = &rest[..n];
    let body = rest[n..].strip_prefix(b" >>\nstream\n")?;
    let body = body.strip_suffix(b"\nendstream")?;
    Some((length, body))
}

/// `re.findall(rb'\(((?:\\.|[^()\\])*)\) Tj', content)`.
fn literals(content: &[u8]) -> Vec<&[u8]> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < content.len() {
        if content[i] == b'(' {
            let start = i + 1;
            let mut j = start;
            loop {
                match content.get(j) {
                    Some(b'\\') if matches!(content.get(j + 1), Some(c) if *c != b'\n') => j += 2,
                    Some(c) if !matches!(c, b'(' | b')' | b'\\') => j += 1,
                    _ => break,
                }
            }
            if content[j..].starts_with(b") Tj") {
                out.push(&content[start..j]);
                i = j + 4;
                continue;
            }
        }
        i += 1;
    }
    out
}

/// `re.sub(rb'\\([\\()])', rb'\1', literal).decode('latin-1')`.
fn unescape(literal: &[u8]) -> String {
    let mut out = String::new();
    let mut i = 0;
    while i < literal.len() {
        if literal[i] == b'\\' && matches!(literal.get(i + 1), Some(b'\\' | b'(' | b')')) {
            out.push(literal[i + 1] as char);
            i += 2;
        } else {
            out.push(literal[i] as char);
            i += 1;
        }
    }
    out
}

pub fn pdf_text(payload: &[u8]) -> Result<String, PdfError> {
    if payload.starts_with(b"%PDF-") && !payload.starts_with(b"%PDF-1.4\n") {
        // The app's parser without its OCR step (founder, 2026-12-09: the check wants a real text layer).
        let (kind, limits) = (earendel_documents::Kind::Pdf, &earendel_documents::LIMITS);
        let document = match earendel_documents::helper() {
            Some(program) => earendel_documents::extract_in_child(&program, kind, payload, limits),
            None => earendel_documents::extract_in_thread(kind, payload, limits),
        }
        .map_err(|_| PdfError("pdf"))?;
        return Ok(document.pages.into_iter().map(|page| page.text).collect::<Vec<_>>().join("\n"));
    }
    if !payload.starts_with(b"%PDF-1.4\n") || !rstrip(payload).ends_with(b"%%EOF") {
        return Err(PdfError("pdf"));
    }
    let start = startxref(payload).ok_or(PdfError("xref"))?;
    let table = &payload[offset(start).min(payload.len())..];
    // re.match(rb'xref\n0 (\d+)\n0000000000 65535 f \n', table)
    let rest = table.strip_prefix(b"xref\n0 ").ok_or(PdfError("xref"))?;
    let n = digits_at(rest, 0);
    if n == 0 {
        return Err(PdfError("xref"));
    }
    let size = int(&rest[..n]);
    let after = rest[n..].strip_prefix(b"\n0000000000 65535 f \n").ok_or(PdfError("xref"))?;
    let entries: Vec<&[u8]> = after.split(|b| *b == b'\n').collect();
    // entries[:int(head[1])-1]: a negative stop counts from the end.
    let take = if size == BigUint::from(0u8) { entries.len().saturating_sub(1) } else { usize::try_from(size - 1u8).unwrap_or(usize::MAX).min(entries.len()) };
    let mut objects: Vec<(usize, &[u8])> = Vec::new();
    for (index, entry) in entries[..take].iter().enumerate() {
        let number = index + 1;
        let valid = entry.len() == 19 && entry[..10].iter().all(u8::is_ascii_digit) && &entry[10..] == b" 00000 n ";
        if !valid {
            return Err(PdfError("xref"));
        }
        let at = offset(&entry[..10]);
        let prefix = format!("{number} 0 obj\n");
        let tail = &payload[at.min(payload.len())..];
        if !tail.starts_with(prefix.as_bytes()) {
            return Err(PdfError("object"));
        }
        let body = &tail[prefix.len()..];
        let end = find(body, b"\nendobj", 0).unwrap_or(body.len());
        objects.push((number, &body[..end]));
    }
    let object = |n: usize| objects.iter().find(|(k, _)| *k == n).map(|(_, v)| *v);
    let one = BigUint::from(1u8);
    // re.search(rb'trailer\n<< /Size (\d+) /Root (\d+) 0 R >>\nstartxref', table)
    let trailer = {
        let mut found = None;
        let mut from = 0;
        while let Some(at) = find(table, b"trailer\n<< /Size ", from) {
            from = at + 1;
            let i = at + 17;
            let a = digits_at(table, i);
            if a == 0 || !table[i + a..].starts_with(b" /Root ") {
                continue;
            }
            let j = i + a + 7;
            let b = digits_at(table, j);
            if b == 0 || !table[j + b..].starts_with(b" 0 R >>\nstartxref") {
                continue;
            }
            found = Some((int(&table[i..i + a]), int(&table[j..j + b])));
            break;
        }
        found
    };
    match trailer {
        Some((size, root)) if size == BigUint::from(objects.len() + 1) && root == one => {}
        _ => return Err(PdfError("trailer")),
    }
    if !contains(object(1).unwrap_or(b""), b"/Type /Catalog") || !contains(object(2).unwrap_or(b""), b"/Type /Pages") {
        return Err(PdfError("pages"));
    }
    let (catalog, tree) = (object(1).unwrap(), object(2).unwrap());
    if !contains(catalog, b"/Pages 2 0 R") {
        return Err(PdfError("catalog"));
    }
    let page_ids: Vec<BigUint> =
        objects.iter().filter(|(_, o)| contains(o, b"/Type /Page ")).map(|(n, _)| BigUint::from(*n)).collect();
    let Some(kids) = kids(tree) else { return Err(PdfError("page tree")) };
    let mut listed = references(kids);
    listed.sort();
    listed.dedup();
    let mut expected = page_ids.clone();
    expected.sort();
    if listed != expected {
        return Err(PdfError("page tree"));
    }
    let pages: Vec<&[u8]> = objects.iter().filter(|(_, o)| contains(o, b"/Type /Page ")).map(|(_, o)| *o).collect();
    let count = search_number(tree, b"/Count ", b"");
    match count {
        Some(c) if !pages.is_empty() && int(c) == BigUint::from(pages.len()) => {}
        _ => return Err(PdfError("pages")),
    }
    let lookup = |n: BigUint| usize::try_from(n).ok().and_then(object).unwrap_or(b"");
    let mut text = Vec::new();
    for page in pages {
        let font = search_number(page, b"/F1 ", b" 0 R");
        let font_ok = font.is_some_and(|f| contains(lookup(int(f)), b"/Type /Font"));
        if !contains(page, b"/Parent 2 0 R") || !font_ok {
            return Err(PdfError("page resources"));
        }
        let content = search_number(page, b"/Contents ", b" 0 R");
        let stream = content.map(|c| lookup(int(c))).unwrap_or(b"");
        let Some((length, body)) = stream_body(stream) else { return Err(PdfError("stream")) };
        if BigUint::from(body.len()) != int(length) {
            return Err(PdfError("stream"));
        }
        if !body.starts_with(b"BT\n") || !body.ends_with(b"\nET") {
            return Err(PdfError("text"));
        }
        for literal in literals(body) {
            text.push(unescape(literal));
        }
    }
    Ok(text.join("\n"))
}

/// A one-page PDF whose content stream is FlateDecode-compressed, as macOS and most writers make them.
#[cfg(test)]
pub(crate) fn test_pdf(content: &str) -> Vec<u8> {
    use std::io::Write;
    let mut z = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
    z.write_all(content.as_bytes()).unwrap();
    let stream = z.finish().unwrap();
    let mut objects: Vec<Vec<u8>> = vec![
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << /Font << /F1 4 0 R >> >> /Contents 5 0 R >>".to_vec(),
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>".to_vec(),
    ];
    let mut last = format!("<< /Length {} /Filter /FlateDecode >>\nstream\n", stream.len()).into_bytes();
    last.extend_from_slice(&stream);
    last.extend_from_slice(b"\nendstream");
    objects.push(last);
    let mut pdf = b"%PDF-1.3\n".to_vec();
    let mut offsets = Vec::new();
    for (i, body) in objects.iter().enumerate() {
        offsets.push(pdf.len());
        pdf.extend_from_slice(format!("{} 0 obj\n", i + 1).as_bytes());
        pdf.extend_from_slice(body);
        pdf.extend_from_slice(b"\nendobj\n");
    }
    let xref = pdf.len();
    pdf.extend_from_slice(format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).as_bytes());
    for at in offsets {
        pdf.extend_from_slice(format!("{at:010} 00000 n \n").as_bytes());
    }
    pdf.extend_from_slice(format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n", objects.len() + 1).as_bytes());
    pdf
}

#[cfg(test)]
mod tests {
    use super::test_pdf;

    /// The rc.12 check failed its pdf case on a right PDF: the reader knew only the old uncompressed writer.
    #[test]
    fn a_compressed_pdf_gives_its_text() {
        let text = super::pdf_text(&test_pdf("BT /F1 12 Tf 72 720 Td (Versa 200 ml di acqua, attendi tre minuti. Codice VERIFICA-307.) Tj ET")).unwrap();
        for wanted in ["200 ml", "tre minuti", "VERIFICA-307"] {
            assert!(text.contains(wanted), "{wanted:?} not in {text:?}");
        }
    }

    /// Still never a pass on a magic header.
    #[test]
    fn a_header_alone_is_not_a_pdf() {
        assert!(super::pdf_text(b"%PDF-1.3\nVERIFICA-307\n%%EOF\n").is_err());
    }
}
