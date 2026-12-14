//! Word (.docx) from the model's Markdown. Port of `docx_runs` and `docx_bytes` in
//! `scripts/write_file_tool.py`: headings in Word's Heading styles, bold, italic and code runs,
//! links as hyperlinks, bullet and numbered lists as Word lists (one level nested), tables as Word
//! tables (bold repeated header row, numbers right-aligned), code blocks, rules, page numbers in
//! the footer; a [pagebreak] line is a page break.

use crate::markdown::{column_aligns, md_document, md_runs, plain, Align, Doc, Run};
use pycompat::pyre;

const NS: &str = r#"xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships""#;
/// `DOCX_STYLES`, written out from the Python tool.
const STYLES: &str = include_str!("docx_styles.xml");

/// `xml.sax.saxutils.escape`: &, < and > (and " when asked).
pub fn xml_escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('>', "&gt;").replace('<', "&lt;")
}

fn attr_escape(text: &str) -> String {
    xml_escape(text).replace('"', "&quot;")
}

/// The parts in a zip, deflated, in the order given.
pub fn zip_bytes(parts: &[(&str, String)]) -> Vec<u8> {
    use std::io::Write;
    let mut out = std::io::Cursor::new(Vec::new());
    {
        let mut archive = zip::ZipWriter::new(&mut out);
        let options = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
        for (name, body) in parts {
            archive.start_file(*name, options).expect("zip entry");
            archive.write_all(body.as_bytes()).expect("zip write");
        }
        archive.finish().expect("zip finish");
    }
    out.into_inner()
}

fn runs_xml(runs: &[Run], rels: &mut Vec<String>, base_bold: bool, title: bool) -> String {
    let mut out = String::new();
    for r in runs {
        let mut props = String::new();
        if r.link.is_some() {
            props.push_str(r#"<w:rStyle w:val="Hyperlink"/>"#);
        }
        if r.code {
            props.push_str(r#"<w:rFonts w:ascii="Courier New" w:hAnsi="Courier New" w:cs="Courier New"/>"#);
        }
        if r.bold && !base_bold {
            props.push_str("<w:b/>");
        }
        if r.italic {
            props.push_str("<w:i/>");
        }
        if title {
            props.push_str(r#"<w:sz w:val="46"/><w:szCs w:val="46"/>"#);
        }
        let props = if props.is_empty() { String::new() } else { format!("<w:rPr>{props}</w:rPr>") };
        let mut run = format!(r#"<w:r>{props}<w:t xml:space="preserve">{}</w:t></w:r>"#, xml_escape(&r.text));
        if let Some(link) = &r.link {
            rels.push(link.clone());
            run = format!(r#"<w:hyperlink r:id="rIdLink{}" w:history="1">{run}</w:hyperlink>"#, rels.len());
        }
        out.push_str(&run);
    }
    out
}

const BORDERS: [&str; 6] = ["top", "left", "bottom", "right", "insideH", "insideV"];

pub fn docx_bytes(text: &str, title: &str) -> Vec<u8> {
    let mut body: Vec<String> = Vec::new();
    let mut rels: Vec<String> = Vec::new();
    // (shape, start, nested shape)
    let mut lists: Vec<(&'static str, u32, Option<&'static str>)> = Vec::new();
    let mut current: Option<(&'static str, usize)> = None;
    let mut blocks = md_document(text);
    let mut title = title.to_string();
    if !title.is_empty() && !matches!(blocks.first(), Some(Doc::Heading(..))) {
        blocks.insert(0, Doc::Heading(1, vec![Run { text: title.clone(), ..Run::default() }]));
    }
    if blocks.is_empty() {
        blocks.push(Doc::Lines(vec![vec![]]));
    }
    for block in &blocks {
        if !matches!(block, Doc::Item(..)) {
            current = None;
        }
        match block {
            Doc::Break => body.push(r#"<w:p><w:r><w:br w:type="page"/></w:r></w:p>"#.into()),
            Doc::Heading(level, runs) => {
                let level = (*level).min(6);
                let mut title_block = "";
                if body.is_empty() {
                    title = plain(runs);
                    title_block = r#"<w:pBdr><w:bottom w:val="single" w:sz="10" w:space="7" w:color="526B7A"/></w:pBdr><w:spacing w:before="0" w:after="320"/>"#;
                }
                body.push(format!(
                    r#"<w:p><w:pPr><w:pStyle w:val="Heading{level}"/>{title_block}</w:pPr>{}</w:p>"#,
                    runs_xml(runs, &mut rels, true, !title_block.is_empty())
                ));
            }
            Doc::Lines(lines) => {
                let lines: Vec<String> = lines.iter().map(|runs| runs_xml(runs, &mut rels, false, false)).collect();
                body.push(format!("<w:p>{}</w:p>", lines.join("<w:r><w:br/></w:r>")));
            }
            Doc::Item(level, label, runs) => {
                let shape = if label.is_some() { "decimal" } else { "bullet" };
                if *level == 0 && current.is_none_or(|c| c.0 != shape) {
                    let start = label.as_deref().and_then(|l| pyre!(r"\d+").match_(l).and_then(|m| m.as_str().parse().ok())).unwrap_or(1);
                    lists.push((shape, start, None));
                    current = Some((shape, lists.len()));
                } else if current.is_none() {
                    lists.push((shape, 1, None));
                    current = Some((shape, lists.len()));
                }
                let (_, id) = current.expect("a list");
                if *level == 1 && lists[id - 1].2.is_none() {
                    lists[id - 1].2 = Some(shape);
                }
                body.push(format!(
                    r#"<w:p><w:pPr><w:pStyle w:val="ListParagraph"/><w:numPr><w:ilvl w:val="{level}"/><w:numId w:val="{id}"/></w:numPr></w:pPr>{}</w:p>"#,
                    runs_xml(runs, &mut rels, false, false)
                ));
            }
            Doc::Code(code) => {
                let lines: Vec<String> = code.split('\n').map(|l| format!(r#"<w:t xml:space="preserve">{}</w:t>"#, xml_escape(l))).collect();
                body.push(format!(r#"<w:p><w:pPr><w:pStyle w:val="Code"/></w:pPr><w:r>{}</w:r></w:p>"#, lines.join("<w:br/>")));
                body.push("<w:p/>".into());
            }
            Doc::Rule => body.push(r#"<w:p><w:pPr><w:pBdr><w:bottom w:val="single" w:sz="6" w:space="1" w:color="A0A0A0"/></w:pBdr></w:pPr></w:p>"#.into()),
            Doc::Table(rows, given) => {
                let aligns = column_aligns(rows, given.as_deref());
                let count = aligns.len();
                let weights: Vec<usize> = (0..count)
                    .map(|c| rows.iter().filter(|r| c < r.len()).map(|r| plain(&md_runs(&r[c])).chars().count()).max().unwrap_or(0).clamp(5, 44))
                    .collect();
                let total: usize = weights.iter().sum();
                let mut widths: Vec<i64> = weights.iter().map(|w| (9638.0 * *w as f64 / total as f64) as i64).collect();
                let sum: i64 = widths.iter().sum();
                if let Some(last) = widths.last_mut() {
                    *last += 9638 - sum;
                }
                let grid: String = widths.iter().map(|w| format!(r#"<w:gridCol w:w="{w}"/>"#)).collect();
                // Borders on the table itself too: macOS Quick Look ignores a table style's borders.
                let borders: String = BORDERS.iter().map(|s| format!(r#"<w:{s} w:val="single" w:sz="4" w:space="0" w:color="808080"/>"#)).collect();
                let mut out = format!(
                    r#"<w:tbl><w:tblPr><w:tblStyle w:val="TableGrid"/><w:tblW w:w="9638" w:type="dxa"/><w:tblBorders>{borders}</w:tblBorders><w:tblLook w:val="04A0" w:firstRow="1" w:lastRow="0" w:firstColumn="0" w:lastColumn="0" w:noHBand="0" w:noVBand="1"/></w:tblPr><w:tblGrid>{grid}</w:tblGrid>"#
                );
                for (number, row) in rows.iter().enumerate() {
                    let header = number == 0;
                    let mut cells = String::new();
                    for column in 0..count {
                        let mut runs = if column < row.len() { md_runs(&row[column]) } else { vec![] };
                        if header {
                            for r in &mut runs {
                                r.bold = true;
                            }
                        }
                        let align = match aligns[column] {
                            Align::R => "right",
                            Align::C => "center",
                            Align::L => "left",
                        };
                        let shade = if header { r#"<w:shd w:val="clear" w:color="auto" w:fill="E0E9ED"/>"# } else { "" };
                        cells.push_str(&format!(
                            r#"<w:tc><w:tcPr><w:tcW w:w="{}" w:type="dxa"/>{shade}</w:tcPr><w:p><w:pPr><w:jc w:val="{align}"/></w:pPr>{}</w:p></w:tc>"#,
                            widths[column],
                            runs_xml(&runs, &mut rels, false, false)
                        ));
                    }
                    let props = if header { "<w:trPr><w:tblHeader/></w:trPr>" } else { "" };
                    out.push_str(&format!("<w:tr>{props}{cells}</w:tr>"));
                }
                out.push_str("</w:tbl>");
                body.push(out);
                body.push("<w:p/>".into());
            }
        }
    }
    let footer_field = r#"<w:r><w:fldChar w:fldCharType="begin"/></w:r><w:r><w:instrText xml:space="preserve"> PAGE </w:instrText></w:r><w:r><w:fldChar w:fldCharType="separate"/></w:r><w:r><w:t>1</w:t></w:r><w:r><w:fldChar w:fldCharType="end"/></w:r>"#;
    let footer = format!(r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><w:ftr {NS}><w:p><w:pPr><w:pStyle w:val="Footer"/></w:pPr>{footer_field}</w:p></w:ftr>"#);
    let document = format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><w:document {NS}><w:body>{}<w:sectPr><w:footerReference w:type="default" r:id="rIdFooter"/><w:pgSz w:w="11906" w:h="16838"/><w:pgMar w:top="1134" w:right="1134" w:bottom="1134" w:left="1134" w:header="567" w:footer="567" w:gutter="0"/></w:sectPr></w:body></w:document>"#,
        body.concat()
    );
    let mut abstract_ = String::new();
    let mut nums = String::new();
    for (number, (shape, start, nested)) in lists.iter().enumerate() {
        let number = number + 1;
        let mut levels = String::new();
        for (level, kind) in [*shape, nested.unwrap_or(shape)].iter().enumerate() {
            let (fmt, sign) = match (*kind, level) {
                ("bullet", 0) => ("bullet", "\u{2022}"),
                ("bullet", _) => ("bullet", "\u{2013}"),
                (_, 0) => ("decimal", "%1."),
                _ => ("decimal", "%2."),
            };
            let first = if level == 0 { *start } else { 1 };
            levels.push_str(&format!(
                r#"<w:lvl w:ilvl="{level}"><w:start w:val="{first}"/><w:numFmt w:val="{fmt}"/><w:lvlText w:val="{}"/><w:lvlJc w:val="left"/><w:pPr><w:ind w:left="{}" w:hanging="360"/></w:pPr></w:lvl>"#,
                xml_escape(sign),
                720 + 360 * level
            ));
        }
        abstract_.push_str(&format!(r#"<w:abstractNum w:abstractNumId="{number}"><w:multiLevelType w:val="hybridMultilevel"/>{levels}</w:abstractNum>"#));
        nums.push_str(&format!(r#"<w:num w:numId="{number}"><w:abstractNumId w:val="{number}"/></w:num>"#));
    }
    let numbering = format!(r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><w:numbering {NS}>{abstract_}{nums}</w:numbering>"#);
    let links: String = rels
        .iter()
        .enumerate()
        .map(|(i, url)| {
            format!(
                r#"<Relationship Id="rIdLink{}" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/hyperlink" Target="{}" TargetMode="External"/>"#,
                i + 1,
                attr_escape(url)
            )
        })
        .collect();
    let document_rels = format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rIdStyles" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles" Target="styles.xml"/><Relationship Id="rIdNumbering" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/numbering" Target="numbering.xml"/><Relationship Id="rIdFooter" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/footer" Target="footer1.xml"/>{links}</Relationships>"#
    );
    let content_types = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
<Default Extension="xml" ContentType="application/xml"/>
<Override PartName="/docProps/core.xml" ContentType="application/vnd.openxmlformats-package.core-properties+xml"/>
<Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/>
<Override PartName="/word/styles.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml"/>
<Override PartName="/word/numbering.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.numbering+xml"/>
<Override PartName="/word/footer1.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.footer+xml"/>
</Types>"#;
    let rels_root = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/>
<Relationship Id="rIdCore" Type="http://schemas.openxmlformats.org/package/2006/relationships/metadata/core-properties" Target="docProps/core.xml"/>
</Relationships>"#;
    let core = format!(
        r#"<cp:coreProperties xmlns:cp="http://schemas.openxmlformats.org/package/2006/metadata/core-properties" xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:title>{}</dc:title><dc:creator/></cp:coreProperties>"#,
        xml_escape(&title)
    );
    zip_bytes(&[
        ("[Content_Types].xml", content_types.to_string()),
        ("_rels/.rels", rels_root.to_string()),
        ("word/document.xml", document),
        ("docProps/core.xml", core),
        ("word/_rels/document.xml.rels", document_rels),
        ("word/styles.xml", STYLES.to_string()),
        ("word/numbering.xml", numbering),
        ("word/footer1.xml", footer),
    ])
}
