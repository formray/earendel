//! EPUB 3 from the model's Markdown. Port of `epub_inline`, `epub_page` and `epub_bytes` in
//! `scripts/write_file_tool.py`: the first # heading is the title, each ## heading (each # heading
//! when there are no ##) starts a chapter, the text before the first chapter is the opening page. A
//! zip with `mimetype` first and stored, META-INF/container.xml, the package (OPF) listing every
//! chapter in reading order, a nav document and one XHTML file per chapter.

use crate::docx::xml_escape;
use crate::markdown::{md_document, md_runs, plain, Doc, Run};
use sha2::{Digest, Sha256};
use std::io::Write;

fn attr(text: &str) -> String {
    xml_escape(text).replace('"', "&quot;")
}

fn inline(runs: &[Run]) -> String {
    runs.iter()
        .map(|r| {
            let mut piece = xml_escape(&r.text);
            if r.code {
                piece = format!("<code>{piece}</code>");
            }
            if r.italic {
                piece = format!("<em>{piece}</em>");
            }
            if r.bold {
                piece = format!("<strong>{piece}</strong>");
            }
            if let Some(link) = &r.link {
                piece = format!(r#"<a href="{}">{piece}</a>"#, attr(link));
            }
            piece
        })
        .collect()
}

fn page(title: &str, body: &str, lang: &str) -> String {
    format!(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<!DOCTYPE html>\n<html xmlns=\"http://www.w3.org/1999/xhtml\" xmlns:epub=\"http://www.idpf.org/2007/ops\" xml:lang=\"{lang}\" lang=\"{lang}\"><head><meta charset=\"utf-8\"/><title>{}</title></head><body>\n{body}\n</body></html>\n",
        xml_escape(title)
    )
}

/// SHA-1, for the name-based UUID (version 5) Python's `uuid.uuid5` makes.
fn sha1(data: &[u8]) -> [u8; 20] {
    let mut h: [u32; 5] = [0x67452301, 0xEFCDAB89, 0x98BADCFE, 0x10325476, 0xC3D2E1F0];
    let mut msg = data.to_vec();
    let bits = (data.len() as u64).wrapping_mul(8);
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend(bits.to_be_bytes());
    for chunk in msg.chunks(64) {
        let mut w = [0u32; 80];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([chunk[4 * i], chunk[4 * i + 1], chunk[4 * i + 2], chunk[4 * i + 3]]);
        }
        for i in 16..80 {
            w[i] = (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1);
        }
        let [mut a, mut b, mut c, mut d, mut e] = h;
        for (i, wi) in w.iter().enumerate() {
            let (f, k) = match i {
                0..=19 => ((b & c) | (!b & d), 0x5A827999),
                20..=39 => (b ^ c ^ d, 0x6ED9EBA1),
                40..=59 => ((b & c) | (b & d) | (c & d), 0x8F1BBCDC),
                _ => (b ^ c ^ d, 0xCA62C1D6),
            };
            let t = a.rotate_left(5).wrapping_add(f).wrapping_add(e).wrapping_add(k).wrapping_add(*wi);
            e = d;
            d = c;
            c = b.rotate_left(30);
            b = a;
            a = t;
        }
        for (x, y) in h.iter_mut().zip([a, b, c, d, e]) {
            *x = x.wrapping_add(y);
        }
    }
    let mut out = [0u8; 20];
    for (i, v) in h.iter().enumerate() {
        out[4 * i..4 * i + 4].copy_from_slice(&v.to_be_bytes());
    }
    out
}

/// `uuid.uuid5(uuid.NAMESPACE_URL, name)`.
pub fn uuid5_url(name: &str) -> String {
    const NAMESPACE_URL: [u8; 16] = [0x6b, 0xa7, 0xb8, 0x11, 0x9d, 0xad, 0x11, 0xd1, 0x80, 0xb4, 0x00, 0xc0, 0x4f, 0xd4, 0x30, 0xc8];
    let mut data = NAMESPACE_URL.to_vec();
    data.extend(name.as_bytes());
    let mut u: [u8; 16] = sha1(&data)[..16].try_into().unwrap_or([0; 16]);
    u[6] = (u[6] & 0x0f) | 0x50;
    u[8] = (u[8] & 0x3f) | 0x80;
    let hex: String = u.iter().map(|b| format!("{b:02x}")).collect();
    format!("{}-{}-{}-{}-{}", &hex[..8], &hex[8..12], &hex[12..16], &hex[16..20], &hex[20..])
}

pub fn epub_bytes(text: &str) -> Vec<u8> {
    let blocks = md_document(text);
    let headings: Vec<(usize, String)> = blocks.iter().filter_map(|b| if let Doc::Heading(l, r) = b { Some((*l, plain(r))) } else { None }).collect();
    let split = if headings.iter().any(|h| h.0 == 2) { 2 } else { 1 };
    let title = headings
        .iter()
        .find(|h| h.0 == 1)
        .map(|h| h.1.clone())
        .filter(|t| !t.is_empty())
        .or_else(|| headings.first().map(|h| h.1.clone()).filter(|t| !t.is_empty()))
        .unwrap_or_else(|| "Book".into());
    let lang = if earendel_i18n::english() { "en" } else { "it" };
    let mut chapters: Vec<(String, Vec<String>)> = Vec::new();
    for block in &blocks {
        if let Doc::Heading(level, runs) = block {
            if *level == split {
                chapters.push((plain(runs), Vec::new()));
            }
            if *level == 1 && split == 2 && plain(runs) == title {
                continue;
            }
        }
        if chapters.is_empty() {
            chapters.push((String::new(), Vec::new()));
        }
        let body = &mut chapters.last_mut().expect("a chapter").1;
        match block {
            Doc::Heading(level, runs) => {
                let level = (*level).min(6);
                body.push(format!("<h{level}>{}</h{level}>", inline(runs)));
            }
            Doc::Lines(lines) => body.push(format!("<p>{}</p>", lines.iter().map(|r| inline(r)).collect::<Vec<_>>().join("<br/>"))),
            Doc::Item(_, label, runs) => {
                let label = label.as_ref().map_or_else(|| "\u{2022} ".to_string(), |l| format!("{} ", xml_escape(l)));
                body.push(format!(r#"<p class="item">{label}{}</p>"#, inline(runs)));
            }
            Doc::Table(rows, _) => {
                let rows: String = rows.iter().map(|row| format!("<tr>{}</tr>", row.iter().map(|c| format!("<td>{}</td>", inline(&md_runs(c)))).collect::<String>())).collect();
                body.push(format!("<table>{rows}</table>"));
            }
            Doc::Code(code) => body.push(format!("<pre><code>{}</code></pre>", xml_escape(code))),
            Doc::Rule | Doc::Break => body.push("<hr/>".into()),
        }
    }
    chapters.retain(|c| !c.0.is_empty() || !c.1.is_empty());
    if chapters.is_empty() {
        chapters.push((title.clone(), vec!["<p></p>".into()]));
    }
    let digest: String = Sha256::digest(text.as_bytes()).iter().map(|b| format!("{b:02x}")).collect();
    let identifier = format!("urn:uuid:{}", uuid5_url(&format!("earendel-epub:{digest}")));
    let files: Vec<(String, String)> = chapters
        .iter()
        .enumerate()
        .map(|(n, (name, _))| (format!("chapter-{}.xhtml", n + 1), if name.is_empty() { title.clone() } else { name.clone() }))
        .collect();
    let manifest: String = files.iter().enumerate().map(|(n, (href, _))| format!(r#"<item id="c{}" href="{href}" media-type="application/xhtml+xml"/>"#, n + 1)).collect();
    let spine: String = (1..=files.len()).map(|n| format!(r#"<itemref idref="c{n}"/>"#)).collect();
    let opf = format!(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<package xmlns=\"http://www.idpf.org/2007/opf\" version=\"3.0\" unique-identifier=\"book-id\"><metadata xmlns:dc=\"http://purl.org/dc/elements/1.1/\"><dc:identifier id=\"book-id\">{identifier}</dc:identifier><dc:title>{}</dc:title><dc:language>{lang}</dc:language><meta property=\"dcterms:modified\">2000-01-01T00:00:00Z</meta></metadata><manifest><item id=\"nav\" href=\"nav.xhtml\" media-type=\"application/xhtml+xml\" properties=\"nav\"/>{manifest}</manifest><spine>{spine}</spine></package>\n",
        xml_escape(&title)
    );
    let links: String = files.iter().map(|(href, name)| format!(r#"<li><a href="{href}">{}</a></li>"#, xml_escape(name))).collect();
    let nav = page(&title, &format!(r#"<nav epub:type="toc" id="toc"><h1>{}</h1><ol>{links}</ol></nav>"#, xml_escape(&title)), lang);
    let container = "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<container version=\"1.0\" xmlns=\"urn:oasis:names:tc:opendocument:xmlns:container\"><rootfiles><rootfile full-path=\"OEBPS/content.opf\" media-type=\"application/oebps-package+xml\"/></rootfiles></container>\n";
    let mut parts: Vec<(String, String)> = vec![
        ("META-INF/container.xml".into(), container.to_string()),
        ("OEBPS/content.opf".into(), opf),
        ("OEBPS/nav.xhtml".into(), nav),
    ];
    for ((href, name), (_, body)) in files.iter().zip(&chapters) {
        parts.push((format!("OEBPS/{href}"), page(name, &body.join("\n"), lang)));
    }
    let mut out = std::io::Cursor::new(Vec::new());
    {
        let mut archive = zip::ZipWriter::new(&mut out);
        let when = zip::DateTime::from_date_and_time(2000, 1, 1, 0, 0, 0).unwrap_or_default();
        let stored = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored).last_modified_time(when);
        archive.start_file("mimetype", stored).expect("zip entry");
        archive.write_all(b"application/epub+zip").expect("zip write");
        let deflated = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated).last_modified_time(when);
        for (name, body) in &parts {
            archive.start_file(name.as_str(), deflated).expect("zip entry");
            archive.write_all(body.as_bytes()).expect("zip write");
        }
        archive.finish().expect("zip finish");
    }
    out.into_inner()
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_book_id_is_python_s_uuid5() {
        // python3 -c "import uuid; print(uuid.uuid5(uuid.NAMESPACE_URL, 'earendel-epub:x'))"
        assert_eq!(super::uuid5_url("earendel-epub:x"), "5b7841fa-68e6-5801-abe7-542cd0f4ac1a");
    }
}
