//! `/learn` in the chat: the person names a folder, manual or datasheet on this Mac and Arc drafts
//! a skill from it (a Hermes Agent gap, 2026-10-30).
//!
//! This module reads the source and answers the three commands; queueing, the draft, validation
//! and promotion are `developer_skill_learning` and its `sources` part, under the rules learning
//! from jobs keeps (the person first, drafts validated, candidates promoted only by the bench).
//!
//! - `/learn PERCORSO` (`/impara`): a file, or a folder read to [`MAX_DEPTH`] levels, at most
//!   [`MAX_FILES`] files. Text (Markdown, plain text, reStructuredText, AsciiDoc, Org, HTML) and the
//!   documents `earendel_documents` reads offline (PDF, Word, PowerPoint, Excel, notebooks). Hidden
//!   files, links and Earendel's own bench (a `bench` folder with `tasks/` or `gate/`) are never read.
//!   The digest names files relative to the source, never by their path on this Mac.
//! - `/guide` (`/skills`): the learned skills, in use, drafts and archived; `/guide NOME` shows one
//!   in full, so the person can read a draft before the bench promotes it.
//! - `/approva NOME` (`/approve`): the person approves a draft learned from a source after reading
//!   it; only then may the bench promote it.
//! - `/dimentica NOME` (`/forget`): deletes one learned skill.

use earendel_core::developer_skill_learning::sources::{Approval, Learned, SHOWN};
use earendel_i18n::{tr, trf};
use std::path::{Path, PathBuf};

pub const MAX_FILES: usize = 40;
pub const MAX_DEPTH: usize = 4;
/// A text file larger than this is not a manual page but data or a log.
pub const MAX_TEXT_BYTES: u64 = 4 * 1024 * 1024;
const TEXT: [&str; 8] = ["md", "markdown", "txt", "rst", "adoc", "org", "html", "htm"];
/// A file's share of the digest is never smaller than this: with many files, the last ones are left
/// out (and counted as not read) rather than cut to a few words each.
const MIN_SHARE: usize = 600;

#[derive(Debug, Clone, PartialEq)]
pub enum Command {
    /// `/learn` with what followed it (empty: the person gave no path).
    Learn(String),
    List,
    /// `/guide NOME`: one skill's full text.
    Show(String),
    Approve(String),
    Forget(String),
}

fn skill_name(word: &str) -> bool {
    !word.is_empty() && word.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

/// The command a chat message is, if it is one: the first word, alone on the message's start.
pub fn command(message: &str) -> Option<Command> {
    let message = message.trim();
    let (word, rest) = match message.split_once(char::is_whitespace) {
        Some((word, rest)) => (word, rest.trim()),
        None => (message, ""),
    };
    match word.to_lowercase().as_str() {
        "/learn" | "/impara" => Some(Command::Learn(rest.to_string())),
        "/guide" | "/skills" if rest.is_empty() => Some(Command::List),
        "/guide" | "/skills" if skill_name(rest) => Some(Command::Show(rest.to_string())),
        "/forget" | "/dimentica" => Some(Command::Forget(rest.to_string())),
        "/approve" | "/approva" => Some(Command::Approve(rest.to_string())),
        _ => None,
    }
}

/// The path the person typed: quotes and «» removed, `~` is `home`.
pub fn expand(typed: &str, home: &Path) -> PathBuf {
    let trimmed = typed.trim().trim_matches(|c| matches!(c, '"' | '\'' | '«' | '»' | '`')).trim();
    if trimmed == "~" {
        return home.to_path_buf();
    }
    match trimmed.strip_prefix("~/") {
        Some(rest) => home.join(rest),
        None => PathBuf::from(trimmed),
    }
}

/// What was read from a source.
#[derive(Debug, Clone, PartialEq)]
pub struct Source {
    /// The file or folder name, as the chat and the draft's metadata show it.
    pub label: String,
    /// Files whose text is in the digest.
    pub files: usize,
    /// Files found but not read (unknown kind, too large, unreadable, over [`MAX_FILES`]).
    pub skipped: usize,
    pub digest: String,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Refusal {
    Missing,
    /// Nothing in it that this module reads.
    Empty,
    /// Earendel's bench: its tasks must never reach what Arc reads (AGENTS.md section 4).
    Bench,
}

fn is_bench(dir: &Path) -> bool {
    dir.file_name().is_some_and(|n| n == "bench") && (dir.join("tasks").is_dir() || dir.join("gate").is_dir())
}

fn hidden(path: &Path) -> bool {
    path.file_name().is_some_and(|n| n.to_string_lossy().starts_with('.'))
}

fn walk(dir: &Path, depth: usize, found: &mut Vec<PathBuf>) -> Result<(), Refusal> {
    if is_bench(dir) {
        return Err(Refusal::Bench);
    }
    let Ok(entries) = std::fs::read_dir(dir) else { return Ok(()) };
    let mut paths: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
    paths.sort();
    for path in paths {
        let Ok(meta) = std::fs::symlink_metadata(&path) else { continue };
        if hidden(&path) || meta.file_type().is_symlink() {
            continue;
        }
        if meta.is_dir() {
            if depth + 1 < MAX_DEPTH {
                walk(&path, depth + 1, found)?;
            } else if is_bench(&path) {
                return Err(Refusal::Bench);
            }
        } else if meta.is_file() {
            found.push(path);
        }
    }
    Ok(())
}

fn extension(path: &Path) -> String {
    path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default()
}

/// HTML as text: scripts and styles dropped, headings as Markdown lines, other tags made spaces or
/// line breaks, the common entities decoded.
pub fn html_text(html: &str) -> String {
    // ASCII only, so byte offsets in `lower` are offsets in `html`.
    let lower = html.to_ascii_lowercase();
    let mut out = String::new();
    let mut i = 0;
    while i < html.len() {
        let rest = &lower[i..];
        if let Some(block) = ["<script", "<style"].iter().find(|b| rest.starts_with(**b)) {
            let close = format!("</{}", &block[1..]);
            let end = rest.find(&close).and_then(|at| rest[at..].find('>').map(|gt| at + gt + 1)).unwrap_or(rest.len());
            i += end;
            continue;
        }
        let c = html[i..].chars().next().unwrap_or(' ');
        if c == '<' {
            let end = rest.find('>').map(|gt| gt + 1).unwrap_or(rest.len());
            let tag = &rest[..end];
            // Block tags end a line, so headings stay on lines of their own.
            if tag.len() > 2 && tag.starts_with("<h") && matches!(tag.as_bytes()[2], b'1'..=b'6') {
                out.push_str("\n# ");
            } else if ["<br", "<p", "</p", "<h", "</h", "<li", "<tr", "<div", "</div"].iter().any(|t| tag.starts_with(t)) {
                out.push('\n');
            } else {
                out.push(' ');
            }
            i += end;
        } else {
            out.push(c);
            i += c.len_utf8();
        }
    }
    for (entity, plain) in [("&nbsp;", " "), ("&lt;", "<"), ("&gt;", ">"), ("&quot;", "\""), ("&#39;", "'"), ("&amp;", "&")] {
        out = out.replace(entity, plain);
    }
    out
}

/// The text of one file, or None when this module does not read it.
fn read(path: &Path) -> Option<String> {
    let name = path.file_name()?.to_string_lossy().into_owned();
    let size = std::fs::metadata(path).ok()?.len();
    if let Some(kind) = earendel_documents::Kind::of(&name) {
        if size > earendel_documents::MAX_DOCUMENT_BYTES as u64 {
            return None;
        }
        let bytes = std::fs::read(path).ok()?;
        let document = earendel_documents::extract(kind, &bytes).ok()?;
        let text: Vec<String> = document.pages.into_iter().map(|p| p.text).collect();
        return Some(text.join("\n"));
    }
    let extension = extension(path);
    if !TEXT.contains(&extension.as_str()) || size > MAX_TEXT_BYTES {
        return None;
    }
    let text = String::from_utf8_lossy(&std::fs::read(path).ok()?).into_owned();
    Some(if extension.starts_with("htm") { html_text(&text) } else { text })
}

/// A line that names a section: Markdown `#`, a numbered heading ("4.2 Registri"), or capitals.
fn heading(line: &str) -> bool {
    let count = line.chars().count();
    if !(3..=80).contains(&count) {
        return false;
    }
    if line.starts_with('#') {
        return true;
    }
    let numbered = line.split_once(' ').is_some_and(|(number, title)| {
        number.chars().next().is_some_and(|c| c.is_ascii_digit())
            && number.trim_end_matches('.').split('.').all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_digit()))
            && title.chars().next().is_some_and(char::is_alphabetic)
            && title.chars().count() >= 3
    });
    let capitals = line.chars().filter(|c| c.is_alphabetic()).count() >= 4 && !line.chars().any(char::is_lowercase);
    numbered || capitals
}

/// One file's share of the digest: its headings first (at most a third), then its text from the
/// start, whitespace squashed, cut at `share` characters.
pub fn excerpt(text: &str, share: usize) -> String {
    let lines: Vec<&str> = text.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    let mut out = String::new();
    let mut used = 0;
    for line in lines.iter().filter(|l| heading(l)) {
        let size = line.chars().count() + 1;
        if used + size > share / 3 {
            break;
        }
        out.push_str(line);
        out.push('\n');
        used += size;
    }
    let body = lines.join(" ");
    let body: String = body.split_whitespace().collect::<Vec<_>>().join(" ");
    out.extend(body.chars().take(share.saturating_sub(used)));
    out
}

/// Read `path` (a file or a folder) into a digest of at most `budget` characters.
pub fn gather(path: &Path, budget: usize) -> Result<Source, Refusal> {
    let Ok(meta) = std::fs::metadata(path) else { return Err(Refusal::Missing) };
    let label = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "sorgente".into());
    if path.ancestors().any(is_bench) {
        return Err(Refusal::Bench);
    }
    let (root, mut files) = if meta.is_dir() {
        let mut found = Vec::new();
        walk(path, 0, &mut found)?;
        (path.to_path_buf(), found)
    } else {
        (path.parent().map(Path::to_path_buf).unwrap_or_default(), vec![path.to_path_buf()])
    };
    let mut skipped = files.len().saturating_sub(MAX_FILES);
    files.truncate(MAX_FILES);
    let mut texts = Vec::new();
    for file in files {
        match read(&file).filter(|t| !t.trim().is_empty()) {
            Some(text) => {
                let shown = file.strip_prefix(&root).map(|p| p.to_string_lossy().into_owned()).unwrap_or(label.clone());
                texts.push((shown, text));
            }
            None => skipped += 1,
        }
    }
    if texts.is_empty() {
        return Err(Refusal::Empty);
    }
    // "### name\n" before and "\n" after each excerpt.
    let overhead: usize = texts.iter().map(|(shown, _)| shown.chars().count() + 6).sum();
    let share = (budget.saturating_sub(overhead) / texts.len()).max(MIN_SHARE);
    let mut digest = String::new();
    let mut files = 0;
    for (shown, text) in &texts {
        let room = budget.saturating_sub(digest.chars().count() + shown.chars().count() + 6);
        if room < MIN_SHARE.min(share) {
            skipped += 1;
            continue;
        }
        digest.push_str(&format!("### {shown}\n{}\n", excerpt(text, share.min(room))));
        files += 1;
    }
    Ok(Source { label, files, skipped, digest })
}

// What the host answers in the chat ------------------------------------------------

pub const LEARN_USAGE: &str = "Scrivi /learn seguito da una cartella o da un file di questo Mac, per esempio /learn ~/Documenti/manuale-sensore. Con /guide vedi le guide imparate, con /dimentica NOME ne cancelli una.";
pub const LEARN_OFF: &str = "L'apprendimento delle guide è spento. Si riaccende in Capacità, alla voce «Impara dal mio uso».";

/// A skill's status word (SHOWN's) in Earendel's language.
fn word(status: &str) -> &str {
    match SHOWN.iter().find(|(folder, _)| *folder == status).map(|(folder, _)| *folder) {
        Some("promoted") => tr("in uso"),
        Some("candidates") => tr("bozza"),
        Some("archived") => tr("archiviata"),
        _ => status,
    }
}

pub fn refused(refusal: &Refusal, typed: &str) -> String {
    match refusal {
        Refusal::Missing => trf!("Non trovo «{}» su questo Mac.", typed.trim()),
        Refusal::Empty => trf!(
            "In «{}» non c'è testo che so leggere: Markdown, testo, HTML, PDF, Word, PowerPoint, Excel o notebook.",
            typed.trim()
        ),
        Refusal::Bench => tr("Qui c'è il banco di prova di Earendel: le sue prove non diventano guide.").to_string(),
    }
}

pub fn queued(source: &Source) -> String {
    let files = if source.files == 1 { "1 file".to_string() } else { trf!("{} file", source.files) };
    let skipped = match source.skipped {
        0 => String::new(),
        1 => tr(" (1 file non letto)").to_string(),
        n => trf!(" ({} file non letti)", n),
    };
    trf!(
        "Ho letto {} da «{}»{}. Scrivo la bozza della guida appena Earendel è libero, con il modello di questa chat. La vedi con /guide; Arc la userà solo dopo che l'avrai letta e approvata con /approva e dopo la verifica sul banco di prova.",
        files,
        source.label,
        skipped
    )
}

pub fn listing(skills: &[Learned]) -> String {
    if skills.is_empty() {
        return tr("Nessuna guida imparata. Con /learn e una cartella o un file Arc ne scrive una.").to_string();
    }
    let mut lines = vec![tr("Guide imparate:").to_string()];
    for skill in skills {
        let status = word(&skill.status);
        let status = if skill.approved { status.to_string() } else { trf!("{} da approvare", status) };
        let from = skill.source.as_ref().map(|s| trf!(", da «{}»", s)).unwrap_or_else(|| tr(", da un lavoro verificato").to_string());
        lines.push(format!("- {} ({status}{from}): {}", skill.name, skill.description));
    }
    lines.push(tr("Con /dimentica NOME ne cancelli una.").to_string());
    lines.join("\n")
}

pub fn shown(name: &str, found: Option<(&str, String)>, awaiting_approval: bool) -> String {
    match found {
        None => trf!("Non c'è una guida imparata che si chiama «{}». Con /guide vedi i nomi.", name.trim()),
        Some((status, text)) => {
            let word = word(status);
            let ask = if awaiting_approval {
                trf!("\n\nViene da un documento: se il testo è giusto, scrivi /approva {} perché Arc possa usarla dopo la verifica sul banco di prova.", name.trim())
            } else {
                String::new()
            };
            trf!("Guida «{}» ({}):\n\n{}{}", name.trim(), word, text.trim(), ask)
        }
    }
}

pub fn approved(name: &str, approval: Approval) -> String {
    match approval {
        Approval::Approved => trf!("Ho approvato la guida «{}». Arc la userà dopo la verifica sul banco di prova.", name.trim()),
        Approval::Already => trf!("La guida «{}» era già approvata.", name.trim()),
        Approval::NoSourceDraft => trf!("Non c'è una bozza da un documento che si chiama «{}». Con /guide vedi i nomi.", name.trim()),
    }
}

pub fn forgotten(name: &str, removed: &[&str]) -> String {
    if removed.is_empty() {
        trf!("Non c'è una guida imparata che si chiama «{}». Con /guide vedi i nomi.", name.trim())
    } else {
        trf!("Ho cancellato la guida «{}».", name.trim())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("skill-sources-job-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn the_three_commands_and_nothing_else() {
        assert_eq!(command("/learn ~/Documenti/manuale"), Some(Command::Learn("~/Documenti/manuale".into())));
        assert_eq!(command("  /Impara   «/Volumes/Disco/datasheet.pdf» "), Some(Command::Learn("«/Volumes/Disco/datasheet.pdf»".into())));
        assert_eq!(command("/learn"), Some(Command::Learn(String::new())));
        assert_eq!(command("/guide"), Some(Command::List));
        assert_eq!(command("/skills"), Some(Command::List));
        assert_eq!(command("/dimentica sensor-registers"), Some(Command::Forget("sensor-registers".into())));
        assert_eq!(command("/approva sensor-registers"), Some(Command::Approve("sensor-registers".into())));
        assert_eq!(command("/guide per il sensore"), None, "a sentence is a chat message");
        assert_eq!(command("/guide sensor-registers"), Some(Command::Show("sensor-registers".into())));
        assert_eq!(command("impara dal manuale"), None);
        assert_eq!(command("/learnx a"), None);
        assert_eq!(command("puoi fare /learn ~/x?"), None);
    }

    #[test]
    fn a_typed_path_loses_its_quotes_and_its_tilde() {
        let home = Path::new("/Users/someone");
        assert_eq!(expand("~/Documenti/manuale", home), home.join("Documenti/manuale"));
        assert_eq!(expand("«~/Documenti/manuale»", home), home.join("Documenti/manuale"));
        assert_eq!(expand("\"/Volumes/Disco/a b.pdf\"", home), PathBuf::from("/Volumes/Disco/a b.pdf"));
        assert_eq!(expand("~", home), home.to_path_buf());
    }

    #[test]
    fn a_folder_is_read_by_kind_with_names_relative_to_it() {
        let dir = tmp("folder");
        let source = dir.join("manuale-sensore");
        std::fs::create_dir_all(source.join("capitoli/dettagli")).unwrap();
        std::fs::write(source.join("README.md"), "# Sensore T1\n\nIl sensore misura la temperatura.\n").unwrap();
        std::fs::write(source.join("capitoli/registri.html"), "<html><style>p{}</style><h2>Registri</h2><p>CTRL &amp; STATUS a 0x10.</p><script>x()</script></html>").unwrap();
        std::fs::write(source.join("capitoli/dettagli/note.txt"), "4.2 Tempi\nAspetta 2 ms dopo l'accensione.").unwrap();
        std::fs::write(source.join("capitoli/foto.png"), [0x89, b'P', b'N', b'G']).unwrap();
        std::fs::write(source.join(".nascosto.md"), "# segreto").unwrap();
        let notebook = r##"{"cells": [{"cell_type": "markdown", "metadata": {}, "source": ["# Calibrazione\n", "Offset di 0.5 gradi."]}], "metadata": {}, "nbformat": 4, "nbformat_minor": 5}"##;
        std::fs::write(source.join("calibrazione.ipynb"), notebook).unwrap();
        let read = gather(&source, 12_000).unwrap();
        assert_eq!((read.label.as_str(), read.files, read.skipped), ("manuale-sensore", 4, 1), "{read:?}");
        assert!(read.digest.contains("### README.md\n# Sensore T1\n"), "{}", read.digest);
        assert!(read.digest.contains("### capitoli/registri.html\n# Registri\n"), "{}", read.digest);
        assert!(read.digest.contains("CTRL & STATUS a 0x10."));
        assert!(!read.digest.contains("x()") && !read.digest.contains("p{}"), "no scripts or styles");
        assert!(read.digest.contains("### capitoli/dettagli/note.txt\n4.2 Tempi\n"));
        assert!(read.digest.contains("Offset di 0.5 gradi."), "notebooks are read too: {}", read.digest);
        assert!(!read.digest.contains("segreto"), "hidden files are not read");
        assert!(!read.digest.contains(&dir.to_string_lossy().into_owned()), "no path of this Mac");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_digest_fits_its_budget_and_every_file_gets_a_share() {
        let dir = tmp("budget");
        for i in 0..5 {
            std::fs::write(dir.join(format!("parte-{i}.md")), format!("# Parte {i}\n{}", "parola ".repeat(3000))).unwrap();
        }
        let read = gather(&dir, 6_000).unwrap();
        assert!(read.digest.chars().count() <= 6_000, "{}", read.digest.chars().count());
        for i in 0..5 {
            assert!(read.digest.contains(&format!("### parte-{i}.md\n# Parte {i}\n")), "file {i} has a share");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_missing_or_empty_source_and_the_bench_are_refused() {
        let dir = tmp("refused");
        assert_eq!(gather(&dir.join("nessuno"), 12_000), Err(Refusal::Missing));
        std::fs::write(dir.join("foto.png"), [0u8; 4]).unwrap();
        assert_eq!(gather(&dir, 12_000), Err(Refusal::Empty));
        let repo = dir.join("earendel");
        std::fs::create_dir_all(repo.join("bench/tasks/t1")).unwrap();
        std::fs::write(repo.join("bench/tasks/t1/request.txt"), "una prova").unwrap();
        std::fs::write(repo.join("README.md"), "# Earendel").unwrap();
        assert_eq!(gather(&repo, 12_000), Err(Refusal::Bench), "a folder holding the bench");
        assert_eq!(gather(&repo.join("bench"), 12_000), Err(Refusal::Bench));
        assert_eq!(gather(&repo.join("bench/tasks/t1/request.txt"), 12_000), Err(Refusal::Bench), "a file inside it");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn headings_are_kept_before_the_text() {
        let text = "SPECIFICHE ELETTRICHE\nTensione 3.3 V.\n4.2 Registri di controllo\nIl registro CTRL.\nuna riga qualunque\n";
        let short = excerpt(text, 120);
        assert!(short.starts_with("SPECIFICHE ELETTRICHE\n"), "{short}");
        assert!(short.chars().count() <= 120);
        assert!(!heading("Tensione 3.3 V."));
        assert!(heading("4.2 Registri di controllo") && heading("## Pinout") && !heading("3.3 V"));
    }

    #[test]
    fn the_replies_say_what_happened() {
        let source = Source { label: "manuale".into(), files: 3, skipped: 1, digest: String::new() };
        assert_eq!(
            queued(&source),
            "Ho letto 3 file da «manuale» (1 file non letto). Scrivo la bozza della guida appena Earendel è libero, con il modello di questa chat. La vedi con /guide; Arc la userà solo dopo che l'avrai letta e approvata con /approva e dopo la verifica sul banco di prova."
        );
        let skills = vec![
            Learned { name: "sensor-registers".into(), status: "candidates", description: "Driving the sensor.".into(), source: Some("manuale".into()), created: "2026-10-30".into(), approved: false },
            Learned { name: "strict-format".into(), status: "promoted", description: "Fixed output.".into(), source: None, created: "2026-10-26".into(), approved: true },
        ];
        assert_eq!(
            listing(&skills),
            "Guide imparate:\n- sensor-registers (bozza da approvare, da «manuale»): Driving the sensor.\n- strict-format (in uso, da un lavoro verificato): Fixed output.\nCon /dimentica NOME ne cancelli una."
        );
        assert!(forgotten("x", &[]).starts_with("Non c'è una guida imparata"));
        assert_eq!(forgotten("sensor-registers", &["promoted"]), "Ho cancellato la guida «sensor-registers».");
        assert_eq!(shown("x", Some(("promoted", "description: d\n\nbody\n".into())), false), "Guida «x» (in uso):\n\ndescription: d\n\nbody");
        assert!(shown("x", Some(("candidates", "b".into())), true).ends_with("scrivi /approva x perché Arc possa usarla dopo la verifica sul banco di prova."));
        assert_eq!(approved("x", Approval::Approved), "Ho approvato la guida «x». Arc la userà dopo la verifica sul banco di prova.");
        assert_eq!(refused(&Refusal::Missing, " ~/x "), "Non trovo «~/x» su questo Mac.");
    }
}
