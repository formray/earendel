//! Static text in linked Word headers and footers. Do not enumerate parts by filename.
//! A document may still contain unused templates or a previous section's references.
use super::{entry, office_text, Cursor, WordView};
use quick_xml::{events::{BytesStart, Event}, Reader};
use std::collections::{HashMap, HashSet};

fn attribute(element: &BytesStart<'_>, name: &[u8]) -> Option<String> {
    let a = element.attributes().flatten().find(|a| a.key.local_name().as_ref() == name)?;
    Some(std::str::from_utf8(&a.value).ok()?.to_string())
}

fn enabled(e: &BytesStart<'_>) -> bool {
    matches!(attribute(e, b"val").as_deref(), None | Some("1" | "on" | "true"))
}

fn even_pages(xml: &[u8]) -> Result<bool, String> {
    let mut reader = Reader::from_reader(xml);
    loop {
        match reader.read_event().map_err(|_| "unreadable")? {
            Event::Start(e) | Event::Empty(e) if e.local_name().as_ref() == b"evenAndOddHeaders" => {
                return Ok(enabled(&e));
            }
            Event::Eof => return Ok(false),
            _ => {}
        }
    }
}

pub(super) fn append(
    zip: &mut zip::ZipArchive<Cursor<&[u8]>>, left: &mut u64, doc: &[u8], text: &mut String, view: &mut WordView,
) -> Result<(), String> {
    const RELS: &str = "word/_rels/document.xml.rels";
    if zip.index_for_name(RELS).is_none() {
        return Ok(());
    }
    let xml = entry(zip, RELS, left)?;
    let mut relations = Reader::from_reader(xml.as_slice());
    let mut links = HashMap::new();
    loop {
        match relations.read_event().map_err(|_| "unreadable")? {
            Event::Start(e) | Event::Empty(e) if e.local_name().as_ref() == b"Relationship" => {
                let (Some(id), Some(kind), Some(target)) = (
                    attribute(&e, b"Id"), attribute(&e, b"Type"), attribute(&e, b"Target"),
                ) else { continue };
                if !matches!(attribute(&e, b"TargetMode").as_deref(), None | Some("Internal")) {
                    continue;
                }
                let name = target.strip_prefix("/word/").unwrap_or(&target);
                let header = kind.ends_with("/header") && name.starts_with("header");
                let footer = kind.ends_with("/footer") && name.starts_with("footer");
                if (header || footer) && name.ends_with(".xml") && !name.contains(['/', '\\']) {
                    if links.len() >= super::LIMITS.max_entries {
                        return Err("too_large".to_string());
                    }
                    links.insert(id, (header, format!("word/{name}")));
                }
            }
            Event::Eof => break,
            _ => {}
        }
    }
    if links.is_empty() {
        return Ok(());
    }
    let mut reader = Reader::from_reader(doc);
    let mut seen = HashSet::new();
    let mut section = false;
    let mut title_page = false;
    let mut even = None;
    // titlePg normally follows the references. Defer selection to the section end.
    let mut pending = Vec::new();
    loop {
        match reader.read_event().map_err(|_| "unreadable")? {
            Event::Start(e) if matches!(e.local_name().as_ref(), b"sectPrChange" | b"del" | b"moveFrom") => {
                reader.read_to_end(e.name()).map_err(|_| "unreadable")?;
            }
            Event::Start(e) if e.local_name().as_ref() == b"sectPr" => {
                section = true;
                title_page = false;
                pending.clear();
            }
            Event::Empty(e) | Event::Start(e) if section => {
                let header = match e.local_name().as_ref() {
                    b"titlePg" => { title_page = enabled(&e); continue; }
                    b"headerReference" => true,
                    b"footerReference" => false,
                    _ => continue,
                };
                let Some((is_header, path)) = attribute(&e, b"id").and_then(|id| links.get(&id)) else { continue };
                if header != *is_header || zip.index_for_name(path).is_none() {
                    continue;
                }
                let variant = match attribute(&e, b"type").as_deref() {
                    Some("first") => "first",
                    Some("even") => {
                        const SETTINGS: &str = "word/settings.xml";
                        if even.is_none() {
                            even = Some(zip.index_for_name(SETTINGS).is_some() && even_pages(&entry(zip, SETTINGS, left)?)?);
                        }
                        if even != Some(true) { continue; }
                        "even"
                    }
                    Some("default") | None => "",
                    _ => continue,
                };
                // One header and one footer per variant in a section.
                if !pending.iter().any(|&(h, v, _)| h == header && v == variant) {
                    pending.push((header, variant, path));
                }
            }
            Event::End(e) if e.local_name().as_ref() == b"sectPr" => {
                section = false;
                for (header, variant, path) in pending.drain(..) {
                    if (variant == "first" && !title_page) || !seen.insert(path) {
                        continue;
                    }
                    let content = office_text(&entry(zip, path, left)?, true, Some(view))?;
                    if !content.trim().is_empty() {
                        text.push('\n');
                        match variant {
                            "first" => text.push_str("First-page "),
                            "even" => text.push_str("Even-page "),
                            _ => {}
                        }
                        text.push_str(if header { "Header\n" } else { "Footer\n" });
                        text.push_str(content.trim());
                    }
                }
            }
            Event::Eof => break,
            _ => {}
        }
    }
    Ok(())
}
