//! Text out of the documents a person attaches to a project, for the developer job's read_file.
//!
//! Datasheets, manuals and papers arrive as PDF, Office files or notebooks (the one-year goal's
//! hardware and neural-network tasks). The chat reads attachments through Open WebUI's own
//! extractor inside its container; the job runs without it, so the host reads them itself,
//! offline, with pinned crates: PDF by page (pdf-extract), .xlsx by sheet (calamine), .docx and
//! .pptx from their XML (zip, quick-xml), notebooks as cells with their outputs (serde_json).
//!
//! Everything is bounded: the document's size, what its archive unpacks to, the time of one
//! extraction, and the text one read returns ([`PAGE_CHARS`], [`READ_CHARS`]).

use std::io::{Cursor, Read};
use std::sync::{mpsc, Condvar, Mutex};
use std::time::Duration;

/// A natural unit (a PDF page, a sheet, a slide, a cell) longer than this is split into several
/// pages at line breaks. A printed datasheet page holds about 2,000–4,000 characters.
pub const PAGE_CHARS: usize = 4_000;
/// The most text one read returns: about 3,000–4,000 tokens. Medium evaluates a prompt at
/// 50–170 tokens/s on the M2 Max (LEARNINGS 2026-10-16), so one read costs 20–80 s when it
/// enters the context, and it is under a tenth of the actor's 144 KiB tool view.
pub const READ_CHARS: usize = 12_000;
/// The largest document kept for reading (datasheets are often 1–10 MB).
pub const MAX_DOCUMENT_BYTES: usize = 16 * 1024 * 1024;

/// What one extraction may cost.
#[derive(Debug, Clone, Copy)]
pub struct Limits {
    /// Total uncompressed size of the archive entries read (a zip bomb stops here).
    pub max_unpacked: u64,
    pub max_entries: usize,
    pub max_pages: usize,
    pub page_chars: usize,
    pub seconds: u64,
}

/// Extractions running at once. A helper process is killed at the time limit; a parser on a
/// thread (no helper) cannot be stopped, only abandoned, and keeps its slot until it ends: with
/// every byte it may inflate bounded ([`Limits::max_unpacked`]) its work is finite, and this
/// keeps abandoned ones from piling up.
const MAX_RUNNING: usize = 2;
static RUNNING: Mutex<usize> = Mutex::new(0);
static FREED: Condvar = Condvar::new();

/// A slot among [`MAX_RUNNING`], waited for at most `wait`; released when dropped.
struct Running;

impl Running {
    fn take(wait: Duration) -> Option<Running> {
        let running = RUNNING.lock().unwrap_or_else(|e| e.into_inner());
        let (mut running, _) = FREED.wait_timeout_while(running, wait, |n| *n >= MAX_RUNNING).unwrap_or_else(|e| e.into_inner());
        if *running >= MAX_RUNNING {
            return None;
        }
        *running += 1;
        Some(Running)
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        *RUNNING.lock().unwrap_or_else(|e| e.into_inner()) -= 1;
        FREED.notify_one();
    }
}

pub const LIMITS: Limits = Limits { max_unpacked: 64 * 1024 * 1024, max_entries: 10_000, max_pages: 2_000, page_chars: PAGE_CHARS, seconds: 30 };

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Pdf,
    Word,
    Excel,
    PowerPoint,
    Notebook,
    /// An audio or video file's transcript (earendel-media), paged like a document; never from a
    /// file name and never parsed here.
    Recording,
    /// An e-mail (.eml) or a mailbox (.mbox), by message.
    Mail,
    /// An iCalendar file (.ics): its events in time order.
    Calendar,
    /// A vCard file (.vcf): one line per contact.
    Contacts,
    /// .doc, .rtf, .odt, .webarchive, through macOS's textutil.
    Legacy,
    Epub,
    /// .zip, .tar, .tar.gz, .tgz: its listing, then the members this crate reads.
    Archive,
}

impl Kind {
    /// The kind a file name says (its extension), or None for every other file.
    pub fn of(name: &str) -> Option<Kind> {
        let extension = name.rsplit_once('.')?.1.to_ascii_lowercase();
        match extension.as_str() {
            "pdf" => Some(Kind::Pdf),
            "docx" => Some(Kind::Word),
            "xlsx" | "xlsm" => Some(Kind::Excel),
            "pptx" => Some(Kind::PowerPoint),
            "ipynb" => Some(Kind::Notebook),
            "eml" | "mbox" => Some(Kind::Mail),
            "ics" => Some(Kind::Calendar),
            "vcf" => Some(Kind::Contacts),
            "doc" | "rtf" | "odt" | "webarchive" => Some(Kind::Legacy),
            "epub" => Some(Kind::Epub),
            "zip" | "tar" | "tgz" => Some(Kind::Archive),
            "gz" if name.to_ascii_lowercase().ends_with(".tar.gz") => Some(Kind::Archive),
            _ => None,
        }
    }

    /// What one page is, for the summary ("3 pages", "2 sheets").
    fn unit(self) -> &'static str {
        match self {
            Kind::Pdf | Kind::Word => "page",
            Kind::Excel => "sheet",
            Kind::PowerPoint => "slide",
            Kind::Notebook => "cell",
            Kind::Recording | Kind::Calendar | Kind::Contacts | Kind::Legacy | Kind::Archive => "page",
            Kind::Mail => "message",
            Kind::Epub => "chapter",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Kind::Pdf => "PDF",
            Kind::Word => "Word document",
            Kind::Excel => "Excel workbook",
            Kind::PowerPoint => "PowerPoint presentation",
            Kind::Notebook => "Jupyter notebook",
            Kind::Recording => "audio or video transcript",
            Kind::Mail => "e-mail",
            Kind::Calendar => "calendar",
            Kind::Contacts => "contacts",
            Kind::Legacy => "text document",
            Kind::Epub => "ePub book",
            Kind::Archive => "archive",
        }
    }

    /// A document to read, not a program's input: a program cannot open it offline without a
    /// parser, so the host does not require a run on it. A workbook is data.
    pub fn is_reference(self) -> bool {
        self != Kind::Excel
    }
}

/// One page as read_file numbers it; `origin` names the unit it came from when that is not
/// simply the PDF page of the same number ("sheet Misure", "slide 2", "page 4, part 2 of 3").
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Page {
    pub origin: Option<String>,
    pub text: String,
}

#[derive(Debug, Clone)]
pub struct Document {
    pub kind: Kind,
    pub pages: Vec<Page>,
}

/// What one read returns: pages `first..=last` of `pages`, `cut` when the first page alone was
/// longer than the read and was shortened.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Excerpt {
    pub text: String,
    pub first: usize,
    pub last: usize,
    pub pages: usize,
    pub cut: bool,
}

impl Excerpt {
    /// The page the next read starts from, when pages are left.
    pub fn next(&self) -> Option<usize> {
        (self.last < self.pages).then_some(self.last + 1)
    }
}

/// A machine reason from an extractor, explained to the person or the model reading the tool.
pub fn error_detail(reason: &str) -> &'static str {
    match reason {
        "encrypted" => "This document is password-protected. Attach an unlocked copy.",
        "too_large" => "This document exceeds the extraction limit. Split it into smaller files.",
        "timed_out" => "Reading this document took too long. Try a smaller section.",
        "busy" => "The document reader is busy. Try again after the current read finishes.",
        _ => "This document could not be read. It may be damaged or incomplete.",
    }
}

/// The text of an ordinary attachment. Delimited tables may use the same Windows-1252
/// encoding accepted by the table engine, while zero bytes distinguish binary data from text.
pub fn attachment_text(name: &str, bytes: &[u8]) -> Option<String> {
    if let Some((encoding, prefix)) = encoding_rs::Encoding::for_bom(bytes) {
        let (text, errors) = encoding.decode_without_bom_handling(&bytes[prefix..]);
        return (!errors && !text.contains('\0')).then(|| text.into_owned());
    }
    if bytes.contains(&0) {
        return None;
    }
    if let Ok(text) = std::str::from_utf8(bytes) {
        return Some(text.to_owned());
    }
    let (_, extension) = name.rsplit_once('.')?;
    if extension.eq_ignore_ascii_case("csv") || extension.eq_ignore_ascii_case("tsv") {
        return Some(encoding_rs::WINDOWS_1252.decode(bytes).0.into_owned());
    }
    None
}


/// [`extract_with`] under [`LIMITS`].
pub fn extract(kind: Kind, bytes: &[u8]) -> Result<Document, String> {
    extract_with(kind, bytes, &LIMITS)
}

/// The document's text, page by page. Errors are short reasons (`unreadable`, `too_large`,
/// `encrypted`, `timed_out`, `busy`), never a parser's panic.
///
/// The parsers run in the helper process `earendel-documents` beside the running program (the
/// app's Resources, next to earendel-host), killed at the time limit with a CPU limit of its
/// own: a hostile document costs a child, not the host. Without the helper (unit tests, a
/// development build that did not build it) they run on a thread of this process instead,
/// bounded the same way except that a timed-out thread can only be abandoned.
///
/// A PDF page with no text layer (a scan, a photographed page) is read by macOS Vision's OCR
/// (earendel-media) when its helper is there; its header then says so.
pub fn extract_with(kind: Kind, bytes: &[u8], limits: &Limits) -> Result<Document, String> {
    let mut document = match helper() {
        Some(program) => extract_in_child(&program, kind, bytes, limits),
        None => extract_in_thread(kind, bytes, limits),
    }?;
    if kind == Kind::Pdf {
        read_scanned(&mut document, bytes);
    }
    Ok(document)
}

/// A page with fewer characters than this has no usable text layer.
const SCANNED_CHARS: usize = 20;

impl Page {
    // A long PDF page is stored in several parts, all with the same physical number.
    fn pdf_number_after(&self, previous: usize) -> usize {
        self.origin.as_deref().and_then(|o| o.strip_prefix("page ")?.split(',').next()?.parse().ok())
            .unwrap_or(previous + 1)
    }
}

/// OCR for the PDF pages without text. A page split in parts has text and names its PDF page
/// ("page 4, part 1 of 2"); an unsplit one is the page after the one before it.
fn read_scanned(document: &mut Document, bytes: &[u8]) {
    let mut numbers = Vec::new();
    let mut number = 0;
    for (index, page) in document.pages.iter().enumerate() {
        number = page.pdf_number_after(number);
        if page.origin.is_none() && page.text.trim().chars().count() < SCANNED_CHARS {
            numbers.push((index, number));
        }
    }
    if numbers.is_empty() || earendel_media::helper().is_none() {
        return;
    }
    let wanted: Vec<usize> = numbers.iter().map(|(_, n)| *n).collect();
    let read = match earendel_media::ocr_pdf_bytes(bytes, &wanted) {
        Ok(read) => read,
        // A page left empty without a word reads like a blank scan; the reason lets the reader
        // tell "no text" from "OCR did not answer" (a busy Mac, 2026-11-26).
        Err(reason) => {
            for (index, number) in numbers {
                document.pages[index].origin = Some(format!("page {number}, a scanned image whose OCR failed ({reason})"));
            }
            return;
        }
    };
    for (index, number) in numbers {
        let Some((_, text)) = read.iter().find(|(n, _)| *n == number) else { continue };
        let text = tidy(text);
        if text.chars().count() > document.pages[index].text.trim().chars().count() {
            document.pages[index] = Page { origin: Some(format!("page {number}, text read from the scanned image (OCR)")), text };
        }
    }
}

impl Document {
    /// A text made elsewhere (a recording's transcript) in pages of [`PAGE_CHARS`], read by the same
    /// excerpts as a document.
    pub fn from_text(kind: Kind, text: &str) -> Document {
        Document { kind, pages: paginate(vec![(None, text.to_string())], &LIMITS) }
    }
}

/// `EARENDEL_DOCUMENTS_BIN`, or `earendel-documents` beside the running program.
pub fn helper() -> Option<std::path::PathBuf> {
    if let Some(path) = std::env::var_os("EARENDEL_DOCUMENTS_BIN").filter(|p| !p.is_empty()) {
        return Some(path.into());
    }
    let beside = std::env::current_exe().ok()?.parent()?.join("earendel-documents");
    beside.is_file().then_some(beside)
}

/// The kind's name on the helper's command line.
pub fn kind_name(kind: Kind) -> &'static str {
    match kind {
        Kind::Pdf => "pdf",
        Kind::Word => "docx",
        Kind::Excel => "xlsx",
        Kind::PowerPoint => "pptx",
        Kind::Notebook => "ipynb",
        Kind::Recording => "recording",
        Kind::Mail => "mail",
        Kind::Calendar => "ics",
        Kind::Contacts => "vcf",
        Kind::Legacy => "legacy",
        Kind::Epub => "epub",
        Kind::Archive => "archive",
    }
}

pub fn kind_named(name: &str) -> Option<Kind> {
    [Kind::Pdf, Kind::Word, Kind::Excel, Kind::PowerPoint, Kind::Notebook, Kind::Mail, Kind::Calendar, Kind::Contacts, Kind::Legacy, Kind::Epub, Kind::Archive]
        .into_iter().find(|k| kind_name(*k) == name)
}

/// What the helper prints: `{"units": [[origin or null, text], ...]}` or `{"error": reason}`.
pub fn helper_main(kind: &str, input: &mut dyn Read, output: &mut dyn std::io::Write) -> std::io::Result<()> {
    let mut bytes = Vec::new();
    input.take(MAX_DOCUMENT_BYTES as u64 + 1).read_to_end(&mut bytes)?;
    let result = match kind_named(kind) {
        None => Err("unknown_kind".to_string()),
        Some(_) if bytes.len() > MAX_DOCUMENT_BYTES => Err("too_large".to_string()),
        Some(kind) => std::panic::catch_unwind(|| units(kind, &bytes, &LIMITS)).unwrap_or_else(|_| Err("unreadable".into())),
    };
    let reply = match result {
        Ok(units) => serde_json::json!({"units": units.into_iter().map(|(o, t)| serde_json::json!([o, t])).collect::<Vec<_>>()}),
        Err(reason) => serde_json::json!({"error": reason}),
    };
    output.write_all(reply.to_string().as_bytes())
}

/// Run the helper on `bytes`: CPU limited to the time limit, killed when it runs past it.
pub fn extract_in_child(program: &std::path::Path, kind: Kind, bytes: &[u8], limits: &Limits) -> Result<Document, String> {
    use std::os::unix::process::CommandExt;
    use std::process::Stdio;
    if bytes.len() > MAX_DOCUMENT_BYTES {
        return Err("too_large".into());
    }
    let _running = Running::take(Duration::from_secs(limits.seconds)).ok_or_else(|| "busy".to_string())?;
    let cpu = limits.seconds.max(1);
    let mut command = earendel_child::command(program);
    command.arg(kind_name(kind)).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).env_clear();
    // SAFETY: setrlimit is async-signal-safe and touches only the child's own limits.
    unsafe {
        command.pre_exec(move || {
            let limit = libc::rlimit { rlim_cur: cpu, rlim_max: cpu };
            if libc::setrlimit(libc::RLIMIT_CPU, &limit) != 0 {
                return Err(std::io::Error::last_os_error());
            }
            Ok(())
        });
    }
    let mut child = command.spawn().map_err(|_| "unreadable".to_string())?;
    let mut stdin = child.stdin.take().expect("piped stdin");
    let owned = bytes.to_vec();
    let writer = std::thread::spawn(move || {
        let _ = std::io::Write::write_all(&mut stdin, &owned);
    });
    let mut stdout = child.stdout.take().expect("piped stdout");
    // Bounded by what pages can hold (a few bytes per character).
    let cap = (limits.max_pages * limits.page_chars * 4 + 1024 * 1024) as u64;
    let reader = std::thread::spawn(move || {
        let mut out = Vec::new();
        let _ = (&mut stdout).take(cap + 1).read_to_end(&mut out);
        out
    });
    let deadline = std::time::Instant::now() + Duration::from_secs(limits.seconds);
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) if std::time::Instant::now() < deadline => std::thread::sleep(Duration::from_millis(10)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                break None;
            }
        }
    };
    let _ = writer.join();
    let out = reader.join().unwrap_or_default();
    let Some(status) = status else { return Err("timed_out".into()) };
    if !status.success() || out.len() as u64 > cap {
        return Err("unreadable".into());
    }
    let reply: serde_json::Value = serde_json::from_slice(&out).map_err(|_| "unreadable".to_string())?;
    if let Some(reason) = reply.get("error").and_then(|r| r.as_str()) {
        return Err(reason.to_string());
    }
    let units: Units = reply
        .get("units")
        .and_then(|u| u.as_array())
        .ok_or_else(|| "unreadable".to_string())?
        .iter()
        .map(|pair| (pair[0].as_str().map(str::to_string), pair[1].as_str().unwrap_or("").to_string()))
        .collect();
    Ok(Document { kind, pages: paginate(units, limits) })
}

/// The parsers on a thread of this process (no helper).
pub fn extract_in_thread(kind: Kind, bytes: &[u8], limits: &Limits) -> Result<Document, String> {
    if bytes.len() > MAX_DOCUMENT_BYTES {
        return Err("too_large".into());
    }
    let running = Running::take(Duration::from_secs(limits.seconds)).ok_or_else(|| "busy".to_string())?;
    let (owned, limits_copy) = (bytes.to_vec(), *limits);
    let (send, receive) = mpsc::channel();
    std::thread::Builder::new()
        .name("earendel-documents".into())
        .spawn(move || {
            let _running = running;
            let units = std::panic::catch_unwind(|| units(kind, &owned, &limits_copy)).unwrap_or_else(|_| Err("unreadable".into()));
            let _ = send.send(units);
        })
        .map_err(|_| "unreadable".to_string())?;
    let units = match receive.recv_timeout(Duration::from_secs(limits.seconds)) {
        Ok(result) => result?,
        Err(_) => return Err("timed_out".into()),
    };
    Ok(Document { kind, pages: paginate(units, limits) })
}

/// The natural units: (origin, text). A PDF page's origin is None (its number is the page's).
type Units = Vec<(Option<String>, String)>;

fn units(kind: Kind, bytes: &[u8], limits: &Limits) -> Result<Units, String> {
    match kind {
        Kind::Pdf => pdf(bytes, limits),
        Kind::Word => word(bytes, limits),
        Kind::Excel => excel(bytes, limits),
        Kind::PowerPoint => slides(bytes, limits),
        Kind::Notebook => notebook(bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes)),
        Kind::Recording => Err("unknown_kind".into()),
        Kind::Mail => more::mail(bytes, limits),
        Kind::Calendar => more::calendar(bytes),
        Kind::Contacts => more::contacts(bytes),
        Kind::Legacy => more::legacy(bytes, limits),
        Kind::Epub => more::epub(bytes, limits),
        Kind::Archive => more::archive(bytes, limits),
    }
}

/// Trailing spaces off every line, runs of blank lines down to one, blank ends removed.
fn tidy(text: &str) -> String {
    let mut out: Vec<&str> = Vec::new();
    for line in text.lines().map(str::trim_end) {
        if line.is_empty() && out.last().map_or(true, |l| l.is_empty()) {
            continue;
        }
        out.push(line);
    }
    while out.last().is_some_and(|l| l.is_empty()) {
        out.pop();
    }
    out.join("\n")
}

/// Units longer than `page_chars` become several pages, cut at line breaks (a longer line is
/// cut where it reaches the limit); at most `max_pages` pages.
fn paginate(units: Units, limits: &Limits) -> Vec<Page> {
    let mut pages: Vec<Page> = Vec::new();
    for (index, (origin, text)) in units.into_iter().enumerate() {
        let pieces = split(&text, limits.page_chars.max(1));
        let count = pieces.len();
        for (part, piece) in pieces.into_iter().enumerate() {
            let origin = match (&origin, count) {
                (origin, 1) => origin.clone(),
                (Some(origin), _) => Some(format!("{origin}, part {} of {count}", part + 1)),
                (None, _) => Some(format!("page {}, part {} of {count}", index + 1, part + 1)),
            };
            if pages.len() == limits.max_pages {
                if let Some(last) = pages.last_mut() {
                    last.text.push_str(OMITTED);
                }
                return pages;
            }
            pages.push(Page { origin, text: piece });
        }
    }
    pages
}

fn split(text: &str, limit: usize) -> Vec<String> {
    let mut pieces = Vec::new();
    let mut current = String::new();
    let mut length = 0;
    for line in text.split('\n') {
        let mut line: Vec<char> = line.chars().collect();
        loop {
            let room = if length == 0 { limit } else { limit.saturating_sub(length + 1) };
            if line.len() <= room {
                if length > 0 {
                    current.push('\n');
                    length += 1;
                }
                current.extend(line.iter());
                length += line.len();
                break;
            }
            if length > 0 {
                pieces.push(std::mem::take(&mut current));
                length = 0;
                continue;
            }
            let rest = line.split_off(limit);
            pieces.push(line.into_iter().collect());
            line = rest;
        }
    }
    if length > 0 || pieces.is_empty() {
        pieces.push(current);
    }
    pieces
}

/// Every Flate stream of the file inflated once with a cap, before the parser inflates them
/// (object streams already while loading): a small PDF must not unpack to gigabytes.
fn flate_within(bytes: &[u8], limits: &Limits) -> Result<(), String> {
    let mut total = 0u64;
    let mut at = 0;
    while let Some(found) = find(bytes, b"stream", at) {
        at = found + 6;
        let start = match bytes.get(at..at + 2) {
            Some([b'\r', b'\n']) => at + 2,
            Some([b'\n', _]) | Some([b'\r', _]) => at + 1,
            _ => continue,
        };
        // No cut at "endstream" (those bytes can sit inside the data): the zlib stream ends by
        // itself. Bytes inflated before a decode error count too.
        let mut decoder = flate2::bufread::ZlibDecoder::new(&bytes[start..]);
        let mut buf = [0u8; 64 * 1024];
        loop {
            match decoder.read(&mut buf) {
                Ok(0) | Err(_) => break,
                Ok(n) => total += n as u64,
            }
            if total > limits.max_unpacked {
                return Err("too_large".into());
            }
        }
        at = start + (decoder.total_in() as usize).max(1);
    }
    Ok(())
}

fn find(data: &[u8], needle: &[u8], from: usize) -> Option<usize> {
    data.get(from..)?.windows(needle.len()).position(|w| w == needle).map(|p| p + from)
}

const OMITTED: &str = "\n[Extraction limit reached here; remaining pages were omitted.]";

fn pdf(bytes: &[u8], limits: &Limits) -> Result<Units, String> {
    flate_within(bytes, limits)?;
    let mut doc = pdf_extract::Document::load_mem(bytes).map_err(|_| "unreadable".to_string())?;
    if doc.is_encrypted() && doc.decrypt("").is_err() {
        return Err("encrypted".into());
    }
    let mut units = Vec::new();
    let pages = doc.get_pages();
    let omitted = pages.len() > limits.max_pages;
    for (number, page_id) in pages.into_iter().take(limits.max_pages) {
        let mut text = String::new();
        {
            let mut output = pdf_extract::PlainTextOutput::new(&mut text);
            // One unreadable page does not hide the others: it reads as a page without text.
            let page = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| pdf_extract::output_doc_page(&doc, &mut output, number)));
            if !matches!(page, Ok(Ok(()))) {
                text.clear();
            }
        }
        // Widget values live in annotations, outside the text drawn on the page.
        for widget in doc.get_page_annotations(page_id).unwrap_or_default() {
            if widget.get(b"Subtype").and_then(|v| v.as_name()).ok() != Some(b"Widget") {
                continue;
            }
            let parent = widget.get(b"Parent").and_then(|v| v.as_reference()).and_then(|id| doc.get_dictionary(id)).ok();
            let field = |key: &[u8]| widget.get(key).ok().or_else(|| parent?.get(key).ok());
            if let (Some(name), Some(value)) = (field(b"T").and_then(|v| pdf_extract::decode_text_string(v).ok()), field(b"V")) {
                let value = pdf_extract::decode_text_string(value).ok().or_else(|| value.as_name().ok().map(|v| String::from_utf8_lossy(v).into_owned()));
                if let Some(value) = value {
                    text.push_str(&format!("\n{name}: {value}"));
                }
            }
        }
        if omitted && units.len() + 1 == limits.max_pages {
            text.push_str(OMITTED);
        }
        units.push((None, tidy(&text)));
    }
    if units.is_empty() {
        return Err("unreadable".into());
    }
    Ok(units)
}

/// The archive, after checking what its entries unpack to.
fn archive<'a>(bytes: &'a [u8], limits: &Limits) -> Result<zip::ZipArchive<Cursor<&'a [u8]>>, String> {
    let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).map_err(|_| "unreadable".to_string())?;
    if zip.len() > limits.max_entries {
        return Err("too_large".into());
    }
    let mut total = 0u64;
    for index in 0..zip.len() {
        let entry = zip.by_index_raw(index).map_err(|_| "unreadable".to_string())?;
        total = total.saturating_add(entry.size());
    }
    if total > limits.max_unpacked {
        return Err("too_large".into());
    }
    Ok(zip)
}

/// One entry's bytes, counted against `left`: what the archive may still inflate (declared sizes
/// can lie, inflated bytes cannot).
fn entry(zip: &mut zip::ZipArchive<Cursor<&[u8]>>, name: &str, left: &mut u64) -> Result<Vec<u8>, String> {
    let file = zip.by_name(name).map_err(|_| "unreadable".to_string())?;
    let mut data = Vec::new();
    file.take(*left + 1).read_to_end(&mut data).map_err(|_| "unreadable".to_string())?;
    if data.len() as u64 > *left {
        return Err("too_large".into());
    }
    *left -= data.len() as u64;
    Ok(data)
}

mod word_margins;
mod word_revisions;
use word_revisions::{Changes, WordView};

/// Added once before current Word text when an extracted part contains tracked text edits.
pub const WORD_REVISION_NOTICE: &str =
    "[Tracked text changes detected. Only current text is shown. Revision history is omitted.]";

/// Word and PowerPoint share text, paragraph and table tags. In Word margins
/// a cached field result (e.g. PAGE = 1) need not describe the current page.
fn office_text(xml: &[u8], skip_fields: bool, mut word: Option<&mut WordView>) -> Result<String, String> {
    use quick_xml::events::Event;
    let mut fields = 0usize;
    let mut changes = Changes::default();
    let mut reader = quick_xml::Reader::from_reader(xml);
    let mut out = String::new();
    let mut inside = false;
    let note_id = |element: &quick_xml::events::BytesStart| {
        element.attributes().flatten().find(|a| a.key.local_name().as_ref() == b"id")
            .and_then(|a| std::str::from_utf8(&a.value).ok()?.parse::<i32>().ok())
    };
    loop {
        let event = reader.read_event().map_err(|_| "unreadable".to_string())?;
        if let Some(view) = word.as_deref_mut() {
            if let Event::Start(e) = &event {
                if matches!(e.local_name().as_ref(), b"trPrChange" | b"pPrChange" | b"rPrChange" | b"sectPrChange") {
                    reader.read_to_end(e.name()).map_err(|_| "unreadable")?;
                    continue;
                }
            }
            if !matches!(event, Event::Eof) && changes.hidden(&event, view) {
                continue;
            }
        }
        match event {
            Event::Eof => break,
            Event::Start(e) if skip_fields && e.local_name().as_ref() == b"fldSimple" => {
                reader.read_to_end(e.name()).map_err(|_| "unreadable")?;
            }
            Event::Start(e) | Event::Empty(e) if skip_fields && e.local_name().as_ref() == b"fldChar" => {
                for a in e.attributes().flatten().filter(|a| a.key.local_name().as_ref() == b"fldCharType") {
                    match a.value.as_ref() {
                        b"begin" => fields += 1,
                        b"end" => fields = fields.saturating_sub(1),
                        _ => {}
                    }
                }
            }
            _ if fields > 0 => continue,
            Event::Start(e) if e.local_name().as_ref() == b"t" => inside = true,
            Event::Start(e) | Event::Empty(e) if e.local_name().as_ref() == b"footnoteReference" => {
                if let Some(id) = note_id(&e) {
                    if let Some(view) = word.as_deref_mut() { view.notes.insert(id); }
                    out.push_str(&format!("[{id}]"));
                }
            }
            Event::Start(e) if e.local_name().as_ref() == b"footnote" && word.is_some() => {
                let live = note_id(&e).filter(|id| word.as_ref().is_some_and(|view| view.notes.contains(id)));
                if let Some(id) = live {
                    out.push_str(&format!("[{id}] "));
                } else {
                    // A removed row or passage may have left its footnote in the package.
                    reader.read_to_end(e.name()).map_err(|_| "unreadable")?;
                }
            }
            Event::End(e) => {
                let name = e.local_name();
                let name = name.as_ref();
                if name == b"t" {
                    inside = false;
                } else if name == b"p" {
                    out.push('\n');
                } else if name == b"tc" {
                    if out.ends_with('\n') {
                        out.pop();
                    }
                    out.push('\t');
                } else if name == b"tr" {
                    if out.ends_with('\t') {
                        out.pop();
                    }
                    out.push('\n');
                }
            }
            Event::Empty(e) => match e.local_name().as_ref() {
                b"tab" => out.push('\t'),
                b"br" | b"cr" => out.push('\n'),
                _ => {}
            },
            Event::Text(e) if inside => out.push_str(&e.decode().map_err(|_| "unreadable".to_string())?),
            Event::CData(e) if inside => out.push_str(&String::from_utf8_lossy(&e)),
            Event::GeneralRef(e) if inside => {
                if let Ok(Some(c)) = e.resolve_char_ref() {
                    out.push(c);
                } else {
                    let name = e.decode().map_err(|_| "unreadable".to_string())?;
                    out.push_str(match name.as_ref() {
                        "amp" => "&",
                        "lt" => "<",
                        "gt" => ">",
                        "quot" => "\"",
                        "apos" => "'",
                        _ => "",
                    });
                }
            }
            _ => {}
        }
    }
    Ok(out)
}

fn word(bytes: &[u8], limits: &Limits) -> Result<Units, String> {
    let mut zip = archive(bytes, limits)?;
    let mut left = limits.max_unpacked;
    let xml = entry(&mut zip, "word/document.xml", &mut left)?;
    let mut view = WordView::default();
    let mut text = office_text(&xml, false, Some(&mut view))?;
    if zip.index_for_name("word/footnotes.xml").is_some() {
        let notes = entry(&mut zip, "word/footnotes.xml", &mut left)?;
        let notes = office_text(&notes, false, Some(&mut view))?;
        if !notes.trim().is_empty() {
            text.push_str("\nFootnotes\n");
            text.push_str(notes.trim());
        }
    }
    word_margins::append(&mut zip, &mut left, &xml, &mut text, &mut view)?;
    if view.changed {
        text.insert_str(0, &format!("{WORD_REVISION_NOTICE}\n"));
    }
    Ok(vec![(None, tidy(&text))])
}

fn slides(bytes: &[u8], limits: &Limits) -> Result<Units, String> {
    let mut zip = archive(bytes, limits)?;
    use quick_xml::events::Event;
    let mut left = limits.max_unpacked;
    let rels = entry(&mut zip, "ppt/_rels/presentation.xml.rels", &mut left)?;
    let mut reader = quick_xml::Reader::from_reader(rels.as_slice());
    let mut targets = std::collections::HashMap::new();
    loop {
        match reader.read_event().map_err(|_| "unreadable".to_string())? {
            Event::Start(e) | Event::Empty(e) if e.local_name().as_ref() == b"Relationship" => {
                let attribute = |name| e.try_get_attribute(name).ok().flatten().map(|a| String::from_utf8_lossy(&a.value).into_owned());
                if attribute("Type").is_some_and(|t| t.ends_with("/slide")) {
                    if let (Some(id), Some(target)) = (attribute("Id"), attribute("Target")) {
                        let path = target.strip_prefix('/').map(str::to_owned).unwrap_or_else(|| format!("ppt/{target}"));
                        targets.insert(id, path);
                    }
                }
            }
            Event::Eof => break,
            _ => {}
        }
    }
    let presentation = entry(&mut zip, "ppt/presentation.xml", &mut left)?;
    let mut reader = quick_xml::Reader::from_reader(presentation.as_slice());
    let mut units = Vec::new();
    loop {
        let e = match reader.read_event().map_err(|_| "unreadable".to_string())? {
            Event::Start(e) | Event::Empty(e) if e.local_name().as_ref() == b"sldId" => e,
            Event::Eof => break,
            _ => continue,
        };
        let id = e.attributes().flatten().find(|a| a.key.prefix().is_some() && a.key.local_name().as_ref() == b"id")
            .ok_or_else(|| "unreadable".to_string())?;
        let path = targets.get(String::from_utf8_lossy(&id.value).as_ref()).ok_or_else(|| "unreadable".to_string())?;
        let xml = entry(&mut zip, path, &mut left)?;
        let number = units.len() + 1;
        let text = office_text(&xml, false, None)?;
        units.push((Some(format!("slide {number}")), tidy(&text)));
    }
    if units.is_empty() { return Err("unreadable".into()); }
    Ok(units)
}

/// A cell as the workbook shows it: numbers as numbers, dates as ISO dates, a formula as its
/// last computed value.
fn cell_text(cell: &calamine::Data) -> String {
    use calamine::Data;
    match cell {
        Data::Empty => String::new(),
        Data::DateTime(value) if value.is_datetime() => {
            let (y, mo, d, h, mi, s, _) = value.to_ymd_hms_milli();
            if (h, mi, s) == (0, 0, 0) {
                format!("{y:04}-{mo:02}-{d:02}")
            } else {
                format!("{y:04}-{mo:02}-{d:02} {h:02}:{mi:02}:{s:02}")
            }
        }
        Data::String(text) => text.replace(['\t', '\n'], " "),
        other => other.to_string(),
    }
}

fn excel(bytes: &[u8], limits: &Limits) -> Result<Units, String> {
    use calamine::Reader;
    // calamine inflates the sheets itself, without a cap: it gets a copy of the archive whose
    // entries were inflated here under the budget and stored uncompressed.
    let mut zip = archive(bytes, limits)?;
    let names: Vec<String> = zip.file_names().map(str::to_string).collect();
    let mut left = limits.max_unpacked;
    let mut stored = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let options = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored).large_file(true);
    for name in names {
        let data = entry(&mut zip, &name, &mut left)?;
        stored.start_file(name.as_str(), options).map_err(|_| "unreadable".to_string())?;
        std::io::Write::write_all(&mut stored, &data).map_err(|_| "unreadable".to_string())?;
    }
    let stored = stored.finish().map_err(|_| "unreadable".to_string())?.into_inner();
    let mut book = calamine::Xlsx::new(Cursor::new(stored)).map_err(|_| "unreadable".to_string())?;
    let mut units = Vec::new();
    for name in book.sheet_names() {
        let range = book.worksheet_range(&name).map_err(|_| "unreadable".to_string())?;
        let lines: Vec<String> = range
            .rows()
            .map(|row| {
                let mut cells: Vec<String> = row.iter().map(cell_text).collect();
                while cells.last().is_some_and(String::is_empty) {
                    cells.pop();
                }
                cells.join("\t")
            })
            .collect();
        units.push((Some(format!("sheet {name}")), tidy(&lines.join("\n"))));
    }
    if units.is_empty() {
        return Err("unreadable".into());
    }
    Ok(units)
}

/// A notebook field that is a string or a list of strings (nbformat 4).
fn joined(value: &serde_json::Value) -> Option<String> {
    match value {
        serde_json::Value::String(text) => Some(text.clone()),
        serde_json::Value::Array(parts) => Some(parts.iter().filter_map(|p| p.as_str()).collect()),
        _ => None,
    }
}

fn notebook(bytes: &[u8]) -> Result<Units, String> {
    let value: serde_json::Value = serde_json::from_slice(bytes).map_err(|_| "unreadable".to_string())?;
    let cells = value.get("cells").and_then(|c| c.as_array()).ok_or_else(|| "unreadable".to_string())?;
    let mut units = Vec::new();
    for (index, cell) in cells.iter().enumerate() {
        let kind = cell.get("cell_type").and_then(|k| k.as_str()).unwrap_or("raw");
        let mut text = cell.get("source").and_then(joined).unwrap_or_default().trim_end().to_string();
        let mut outputs = Vec::new();
        for output in cell.get("outputs").and_then(|o| o.as_array()).into_iter().flatten() {
            match output.get("output_type").and_then(|t| t.as_str()) {
                Some("stream") => outputs.extend(output.get("text").and_then(joined)),
                Some("error") => {
                    let field = |k: &str| output.get(k).and_then(|v| v.as_str()).unwrap_or("").to_string();
                    outputs.push(format!("{}: {}", field("ename"), field("evalue")));
                }
                Some(_) => {
                    let data = output.get("data").and_then(|d| d.as_object());
                    for (mime, content) in data.into_iter().flatten() {
                        if mime == "text/plain" {
                            outputs.extend(joined(content));
                        } else if !mime.starts_with("text/") && !mime.contains("json") {
                            outputs.push(format!("[{mime} output]"));
                        }
                    }
                }
                None => {}
            }
        }
        if !outputs.is_empty() {
            let shown: Vec<&str> = outputs.iter().map(|o| o.trim_end()).collect();
            text = format!("{text}\n[output]\n{}", shown.join("\n"));
        }
        units.push((Some(format!("cell {}, {kind}", index + 1)), tidy(&text)));
    }
    Ok(units)
}

const NO_TEXT: &str = "(no text on this page: it may be a scanned image)";

impl Document {
    /// Direct PDF reading uses file order, independently of printed page labels.
    /// Empty pages count, but never supply evidence. A bounded extraction may
    /// stop early, so the number of stored parts cannot be used as a page total.
    pub fn pdf_context(&self) -> String {
        let mut out = String::new();
        let (mut number, mut last) = (0, 0);
        for page in &self.pages {
            number = page.pdf_number_after(number);
            if page.text.trim().is_empty() {
                continue;
            }
            if number != last {
                if !out.is_empty() {
                    out.push_str("\n\n");
                }
                out.push_str(&format!("--- PDF page {number} ---\n"));
                last = number;
            } else {
                out.push('\n');
            }
            out.push_str(&page.text);
        }
        out
    }

    pub fn has_text(&self) -> bool {
        self.pages.iter().any(|p| !p.text.trim().is_empty())
    }

    /// "PDF, 3 pages"; a unit split into several pages still counts once in its own name only
    /// when nothing was split.
    pub fn summary(&self) -> String {
        let count = self.pages.len();
        let unit = if self.pages.iter().any(|p| p.origin.as_deref().is_some_and(|o| o.contains(", part "))) { "page" } else { self.kind.unit() };
        let mut summary = format!("{}, {count} {unit}{}", self.kind.label(), if count == 1 { "" } else { "s" });
        if self.pages.last().is_some_and(|p| p.text.ends_with(OMITTED)) {
            summary.push_str(&format!(" (extraction stopped after page {count}; more content was omitted)"));
        }
        summary
    }

    fn header(&self, number: usize) -> String {
        let total = self.pages.len();
        match &self.pages[number - 1].origin {
            Some(origin) => format!("--- page {number} of {total}: {origin} ---\n"),
            None => format!("--- page {number} of {total} ---\n"),
        }
    }

    /// Pages from `page` (1-based) for at most `chars` characters of page text; always at least
    /// that page, cut when it alone is longer.
    pub fn excerpt(&self, page: usize, chars: usize) -> Result<Excerpt, String> {
        let total = self.pages.len();
        if page == 0 || page > total {
            return Err("page_out_of_range".into());
        }
        let (mut text, mut used, mut last, mut cut) = (String::new(), 0usize, page - 1, false);
        for number in page..=total {
            let body = &self.pages[number - 1].text;
            let body = if body.trim().is_empty() { NO_TEXT } else { body.as_str() };
            let length = body.chars().count();
            if number > page && used + length > chars {
                break;
            }
            if number > page {
                text.push('\n');
            }
            text.push_str(&self.header(number));
            if length > chars {
                text.extend(body.chars().take(chars));
                cut = true;
            } else {
                text.push_str(body);
            }
            used += length.min(chars);
            last = number;
            if cut {
                break;
            }
        }
        Ok(Excerpt { text, first: page, last, pages: total, cut })
    }
}

mod more;

#[cfg(test)]
mod tests;
