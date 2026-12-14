//! A finished job's answer in the chat (founder, 2026-11-30: «a me interessa sempre il risultato in
//! chat … quello che ha fatto dovrebbe essere dentro una sessione per cui l'utente se vuole la apre»):
//!
//! 1. the result: the files themselves are the message's `files` (a picture shown, a sound or video with
//!    its player, any other file as a chip), and one or two sentences say what was made and, for a program
//!    the person runs, the one command;
//! 2. the facts to know before using it, as a short list, only when there are some;
//! 3. one closed line, «What Arc did · N steps · time», holding everything else: the reasoning and each
//!    step, what ran and what came out, how to run it from the project folder, Arc's own account, the
//!    project's sources.
//!
//! The line is a plain `<details>` (Open WebUI draws it closed); the page links it to the right-hand
//! panel's activity (loader.js). Open WebUI 0.11.4 ends a `<details>` at the first `</details>` inside
//! it, so nothing inside is another `<details>`: the steps are written as text ([`super::live`]).

use super::*;
use crate::language::pick;

/// The facts a delivery records that are about how the job ran, not about the result: said in the
/// details. The open terminal is the default level, so its note came with every job (founder,
/// 2026-11-30: the QR code's answer listed it under «Worth a look»).
/// In either language: the job wrote it where its command ran, the answer follows the request's.
pub fn about_the_run(note: &str) -> bool {
    let italian = earendel_job::developer_checker::OPEN_TERMINAL_NOTE;
    note == italian || earendel_i18n::english_of(italian) == Some(note)
}

/// The note made of finish's `how_to_use` («Come si usa: …»), in either language.
pub fn how_to_use(note: &str) -> bool {
    let italian = "Come si usa: {}";
    [Some(italian), earendel_i18n::english_of(italian)].into_iter().flatten().any(|head| note.starts_with(head.trim_end_matches("{}")))
}

/// The language of the texts Earendel writes for this turn (status lines, a job's steps and its answer's
/// fixed words): the app's, whatever the request's (founder, 2026-12-05: «se l'interfaccia è inglese
/// tutto in inglese e se in italiano tutto in italiano»). The model still answers in the request's
/// language: the brief names it (`developer_brief::request_language`). `request` is kept for callers.
pub fn request_english(_request: &str) -> Option<bool> {
    Some(earendel_i18n::english())
}

/// `f` in the app's language ([`request_english`]).
pub fn in_request_language<T>(request: &str, f: impl FnOnce() -> T) -> T {
    match request_english(request) {
        Some(english) => earendel_i18n::in_language(english, f),
        None => f(),
    }
}

/// What a finished job's answer is made of, before it is written ([`compose`]).
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Parts {
    pub result: Vec<String>,
    pub facts: Vec<String>,
    pub details: Vec<String>,
}

/// What the host knows of a delivered project when it writes the answer.
pub struct Delivered<'a> {
    /// The first sentence ([`delivery_headline`]): «Done.», or why the job stopped.
    pub headline: String,
    /// What was made and how to use it ([`delivery_parts`] or [`checked_file_directions`]).
    pub what: String,
    pub how: Vec<String>,
    /// The files handed to the chat as files of their own ([`media_fact`] each).
    pub made: Vec<String>,
    /// Whether those files are what the request asked for (a picture, a sound, a data file, a named
    /// document): then they are the result, and the program that wrote them is in the details.
    pub file_asked: bool,
    pub request: &'a str,
    pub summary: &'a Value,
    pub acceptance: &'a Value,
    /// The host's other lines: facts to know (a migration, a target no code can guarantee) and details
    /// (the helpers that worked, the model that stood in, where the project ran).
    pub more_facts: Vec<String>,
    pub more_details: Vec<String>,
    /// The ZIP of the sources when it is not one of the message's files: a link in the details.
    pub sources: Option<&'a Value>,
}

/// A JSON list's items, or none.
pub fn list(value: &Value) -> &[Value] {
    value.as_array().map(Vec::as_slice).unwrap_or(&[])
}

/// One text without a leading or trailing blank, or nothing.
fn kept(text: &str) -> Option<String> {
    let text = text.trim();
    (!text.is_empty()).then(|| text.to_string())
}

/// The answer's parts from what the host knows: nothing is lost, only placed.
pub fn parts(d: &Delivered<'_>) -> Parts {
    let mut out = Parts::default();
    let made = (!d.made.is_empty()).then(|| trf!("Ho creato {}.", d.made.join(", ")));
    match (&made, d.file_asked) {
        (Some(made), true) => {
            out.result.push(format!("{} {made}", d.headline));
            // The program that wrote the file, and how to run it again, are part of how it was made.
            out.details.extend(kept(&d.what));
        }
        _ => {
            out.result.push(kept(&format!("{} {}", d.headline, d.what)).unwrap_or_default());
            out.result.extend(made);
        }
    }
    // Arc wrote no account (a delivery at a limit): the host's sentence of the files written and the
    // checks that ran is what was made, said in the body (live 2026-11-30, G3).
    let by_host = d.acceptance["summary_by_host"] == true;
    if by_host {
        out.result.extend(d.summary.as_str().and_then(kept));
    }
    // A job that went quiet after its checks passed delivered like any other; why it stopped is a detail.
    if d.acceptance["limit"] == "checks_passed_quiet" {
        out.details.push(earendel_job::developer_checker::limit_headline("checks_passed_quiet").to_string());
    }
    out.details.extend(d.how.iter().filter_map(|h| kept(h)));
    if d.made.is_empty() {
        out.facts.extend(media_notice(&[], d.request));
    }
    // A page the job left unchanged still has what the browser saw of it (codex/page-facts).
    let unchanged_page = d.acceptance["state"] == "no_changes"
        && !earendel_job::developer_checker::page_observations(list(&d.acceptance["facts"])).is_empty();
    let facts_state = d.acceptance["state"] == "facts" || unchanged_page;
    if facts_state {
        let facts = list(&d.acceptance["facts"]);
        let lines = earendel_job::developer_checker::facts_lines(facts);
        if lines.is_empty() {
            out.facts.push(tr("Durante il lavoro non è stato eseguito nessun comando, test o prova della pagina.").to_string());
        }
        // A check the host ran that failed is said as it is; a command Arc ran is a detail, and that some
        // did not succeed is the fact, counted (live 2026-11-30: a failed `rm -rf build/sample && …` was
        // printed whole in the answer's body).
        // The page's observations are facts of their own, below; a failed line does not repeat them.
        let host: Vec<Value> = facts.iter().filter(|f| f["by"] != "model").map(|f| {
            let mut f = f.clone();
            if let Some(o) = f.as_object_mut() { o.remove("observations"); }
            f
        }).collect();
        out.facts.extend(earendel_job::developer_checker::failed_lines(&host).into_iter().map(|l| l.trim_start_matches("- ").to_string()));
        // What the browser saw of the delivered page, each once, among the facts; the details keep them
        // under their check in «What ran and what came out» (codex/page-facts).
        out.facts.extend(earendel_job::developer_checker::page_observations(facts));
        let ran = facts.iter().filter(|f| f["by"] == "model").count();
        let failed = facts.iter().filter(|f| f["by"] == "model" && !py::truthy(&f["ok"])).count();
        if failed > 0 {
            out.facts.push(trf!("Comandi eseguiti da Arc non riusciti: {} su {} (sono in «Cosa ha fatto Arc»).", failed, ran));
        }
        // How to use it, as finish states it (a service's routes, a library's import and one call): the
        // answer's use line, one line of the model's text made inert, when the host's sentence gives no
        // command (it quotes one in backticks), else a detail after it.
        let typed = d.what.contains('`');
        for note in list(&d.acceptance["notes"]).iter().map(py::str_of) {
            if how_to_use(&note) && !typed {
                let line = pycompat::pyre!(r"`{3,}").sub("`", &pycompat::text::split_ws(&note).join(" "), 0);
                out.result.push(inert(&line));
            } else if about_the_run(&note) || how_to_use(&note) {
                out.details.push(note);
            } else {
                out.facts.push(note);
            }
        }
    }
    out.facts.extend(d.more_facts.iter().filter_map(|f| kept(f)));
    if !by_host {
        out.details.extend(kept(&with_summary_checked("", d.summary, d.acceptance)));
    }
    if facts_state {
        let facts = list(&d.acceptance["facts"]);
        let lines = earendel_job::developer_checker::facts_lines(facts);
        if !lines.is_empty() {
            out.details.push(trf!("Cosa è stato eseguito e cosa è uscito:\n\n{}", lines.join("\n")));
        }
        out.details.extend(earendel_job::developer_checker::reasoning_line(facts));
    }
    out.details.extend(d.more_details.iter().filter_map(|x| kept(x)));
    if let Some(card) = d.sources {
        let name = py::str_of(&card["name"]).replace(['[', ']'], "");
        let id = py::str_of(&card["id"]);
        out.details.push(trf!("Sorgenti del progetto: [{}]({})", name, format!("/api/v1/files/{id}/content?attachment=true")));
    }
    out
}

/// The closed line's title: what Arc did, how many steps and how long they took.
pub fn job_line(steps: usize, seconds: Option<f64>) -> String {
    let mut line = pick("Cosa ha fatto Arc", "What Arc did").to_string();
    if steps > 0 {
        let noun = if steps == 1 { pick("passo", "step") } else { pick("passi", "steps") };
        line.push_str(&format!(" \u{b7} {steps} {noun}"));
    }
    if let Some(seconds) = seconds.filter(|s| *s >= 0.0) {
        let whole = seconds.round() as i64;
        line.push_str(&if whole < 60 { format!(" \u{b7} {whole} s") } else { format!(" \u{b7} {} min {} s", whole / 60, whole % 60) });
    }
    line
}

/// Text that cannot open or close a `<details>` in Open WebUI's Markdown (a command's output, a diff).
fn inert(text: &str) -> String {
    text.replace("<details", "\u{2039}details").replace("</details", "\u{2039}/details")
}

/// File names, paths and commands as written: every underscore outside code (fenced, indented or a
/// span), a link's address, a web address and the line's HTML is escaped, so Markdown never reads `find_duplicates.py, tests/test_find_duplicates.py` as
/// emphasis (tester 2026-11-30: «findduplicates.py»).
fn literal(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut fenced = false;
    // Inside raw HTML code (`<code>`, `<pre>`): its closing tag.
    let mut raw: Option<&str> = None;
    for (n, line) in text.split('\n').enumerate() {
        if n > 0 {
            out.push('\n');
        }
        let mut line = line;
        if let Some(close) = raw {
            match line.find(close) {
                Some(at) => {
                    out.push_str(&line[..at + close.len()]);
                    line = &line[at + close.len()..];
                    raw = None;
                }
                None => {
                    out.push_str(line);
                    continue;
                }
            }
        }
        if line.trim_start().starts_with("```") {
            fenced = !fenced;
            out.push_str(line);
            continue;
        }
        // A fenced block, or a line indented as code: as written.
        if fenced || line.starts_with("    ") || line.starts_with('\t') {
            out.push_str(line);
            continue;
        }
        let chars: Vec<char> = line.chars().collect();
        let mut i = 0;
        while i < chars.len() {
            let c = chars[i];
            // A code span: its run of backticks up to the same run again (no closing run: plain text).
            if c == '`' {
                let run = chars[i..].iter().take_while(|&&b| b == '`').count();
                let close = (i + run..chars.len()).find(|&j| chars[j..].iter().take_while(|&&b| b == '`').count() == run
                    && (j == 0 || chars[j - 1] != '`'));
                if let Some(j) = close {
                    out.extend(&chars[i..j + run]);
                    i = j + run;
                    continue;
                }
            }
            // Raw HTML code: up to its closing tag, on this line or a later one.
            if c == '<' {
                let rest: String = chars[i..].iter().collect::<String>().to_lowercase();
                if let Some(close) = [("<code", "</code>"), ("<pre", "</pre>")].iter().find(|(open, _)| rest.starts_with(open)).map(|(_, close)| *close) {
                    match rest.find(close) {
                        Some(at) => {
                            let end = i + rest[..at + close.len()].chars().count();
                            out.extend(&chars[i..end]);
                            i = end;
                        }
                        None => {
                            out.extend(&chars[i..]);
                            i = chars.len();
                            raw = Some(close);
                        }
                    }
                    continue;
                }
            }
            // An HTML tag, a link's address or a bare web address: as written.
            let web = chars[i..].starts_with(&['h', 't', 't', 'p', ':', '/', '/']) || chars[i..].starts_with(&['h', 't', 't', 'p', 's', ':', '/', '/']);
            let end = match c {
                '<' => chars[i..].iter().position(|&e| e == '>').map(|p| i + p),
                '(' if i > 0 && chars[i - 1] == ']' => chars[i..].iter().position(|&e| e == ')').map(|p| i + p),
                'h' if web => Some(chars[i..].iter().position(|e| e.is_whitespace()).map_or(chars.len(), |p| i + p) - 1),
                _ => None,
            };
            if let Some(end) = end {
                out.extend(&chars[i..=end]);
                i = end + 1;
                continue;
            }
            if c == '_' && (i == 0 || chars[i - 1] != '\\') {
                out.push('\\');
            }
            out.push(c);
            i += 1;
        }
    }
    out
}

/// The answer as the chat stores it: the result, the facts as a list, then the closed line with the rest.
pub fn compose(result: &[String], facts: &[String], title: &str, details: &[String]) -> String {
    let mut out: Vec<String> = result.iter().filter_map(|r| kept(r)).map(|r| literal(&r)).collect();
    let facts: Vec<String> = facts.iter().filter_map(|f| kept(f)).map(|f| format!("- {}", literal(&f.replace('\n', " ")))).collect();
    if !facts.is_empty() {
        out.push(facts.join("\n"));
    }
    let inside: Vec<String> = details.iter().filter_map(|d| kept(d)).map(|d| literal(&inert(&d))).collect();
    if !inside.is_empty() {
        let title = title.replace(['<', '>'], "");
        out.push(format!("<details>\n<summary>{title}</summary>\n\n{}\n</details>", inside.join("\n\n")));
    }
    out.join("\n\n")
}

/// The whole answer: the result, the facts, the change's «Review or undo» line when there is one (`undo`),
/// then the closed line holding what the host says first (how to run it, Arc's account, what ran, the
/// sources), the job's story (`blocks`: plan, reasoning, steps) and the diffs (`card`).
pub fn message(result: &[String], facts: &[String], details: &[String], title: &str, blocks: &str, card: &str, undo: &str) -> String {
    let mut inside = details.to_vec();
    inside.push(blocks.to_string());
    inside.push(card.to_string());
    let mut text = compose(result, facts, "", &[]);
    if let Some(undo) = kept(undo).map(|u| literal(&u)) {
        text = if text.is_empty() { undo } else { format!("{text}\n\n{undo}") };
    }
    let closed = compose(&[], &[], title, &inside);
    [text, closed].into_iter().filter(|p| !p.is_empty()).collect::<Vec<_>>().join("\n\n")
}

/// The page a page job delivered: the one its finish check opened, else a page at the project's top
/// (`index.html` first), as the window picks the page it opens by itself (ChatBrowser.swift).
pub fn delivered_page(rows: &[Value], files: &Value) -> Option<String> {
    let files: Vec<&str> = list(files).iter().filter_map(Value::as_str).collect();
    let html = |name: &str| name.to_ascii_lowercase().ends_with(".html") || name.to_ascii_lowercase().ends_with(".htm");
    let checked = rows.iter().rev().find(|row| row["phase"] == "check" && row["origin"] == "finish" && row["profile"] == "check_web" && row["ok"] == true)
        .and_then(|row| row["path"].as_str())
        .filter(|path| html(path) && files.contains(path));
    if let Some(path) = checked {
        return Some(path.to_string());
    }
    // The project's top, else the folder a small server serves its page from (rc.5 walk: a Node server's public/).
    let pages_in = |folder: &str| -> Vec<&str> {
        files.iter().copied().filter(|f| html(f) && f.rsplit_once('/').map_or(folder.is_empty(), |(dir, _)| dir == folder)).collect()
    };
    let pages = std::iter::once("").chain(PAGE_FOLDERS).map(pages_in).find(|pages| !pages.is_empty())?;
    pages.iter().find(|f| f.rsplit('/').next().is_some_and(|n| n.eq_ignore_ascii_case("index.html"))).or(pages.iter().min()).map(|f| f.to_string())
}

/// The folders a small server serves a project's page from, beside the project's top: a delivered page there
/// is the delivery's page (rc.5 walk, 2026-12-06: Node's `public/index.html` read as «un'app con finestra»).
pub const PAGE_FOLDERS: [&str; 2] = ["public", "static"];

/// The «Open» control of a page job's answer: a link the window answers by showing the page `relative`
/// of the project `slug` in the side panel's Browser tab (EarendelWindow, `/earendel/open-page`).
pub fn open_page(slug: &str, relative: &str) -> String {
    let id = crate::task_loop::artifacts::artifact_id(slug, relative);
    let name = relative.rsplit('/').next().unwrap_or(relative);
    format!("[{}](/earendel/open-page?id={id}&name={})", pick("Apri", "Open"), crate::chat_commands::quote(name))
}

/// The «Open» of a delivery ([`open_page`]): its project from the job's receipt binding
/// (`workspace_slug`), its page from [`delivered_page`]; none when the files asked for are the result.
pub fn page_link(receipt: &Value, rows: &[Value], files: &Value, file_asked: bool, dir: Option<&std::path::Path>, open: bool) -> Option<String> {
    let slug = receipt.get("workspace_slug").filter(|slug| py::slug_ok(slug))?.as_str()?;
    (!file_asked).then(|| page_to_open(dir, rows, files, open)).flatten().map(|page| open_page(slug, &page))
}

/// The page a delivery opens, the same in both chats (Open WebUI's «Apri», the native chat's open link):
/// its page file ([`delivered_page`]), else the delivered source of a server that serves its own page
/// (rc.5 walk: a counter's page in main.js), whose live route starts that server: only at the open level
/// (`open`), since at Protected and Ask the host starts no project's server.
pub fn page_to_open(dir: Option<&std::path::Path>, rows: &[Value], files: &Value, open: bool) -> Option<String> {
    let delivered = |name: &String| list(files).iter().any(|f| f.as_str() == Some(name));
    delivered_page(rows, files).or_else(|| dir.filter(|_| open).and_then(crate::task_loop::project_server::served_page).filter(delivered))
}

/// What a delivery is, with the page's «Open» after it when there is one.
pub fn with_open(what: &str, open: Option<&str>) -> String {
    match open {
        Some(link) => format!("{} {link}", what.trim_end()),
        None => what.to_string(),
    }
}

/// The kinds of text document a request can name, and their content type.
const DOCUMENTS: [(&str, &str); 24] = [
    ("srt", "text/plain"), ("vtt", "text/vtt"), ("sql", "text/plain"), ("csv", "text/csv"), ("tsv", "text/tab-separated-values"),
    ("json", "application/json"), ("txt", "text/plain"), ("md", "text/markdown"), ("markdown", "text/markdown"), ("yaml", "text/plain"),
    ("yml", "text/plain"), ("xml", "application/xml"), ("ics", "text/calendar"), ("vcf", "text/vcard"), ("toml", "text/plain"),
    ("ini", "text/plain"), ("gpx", "application/gpx+xml"), ("kml", "application/vnd.google-earth.kml+xml"), ("geojson", "application/geo+json"),
    ("pdf", "application/pdf"), ("ipynb", "application/x-ipynb+json"), ("tex", "text/plain"), ("bib", "text/plain"), ("dot", "text/plain"),
];

/// The document kinds a request asks to be made («Write an SRT subtitle file…», «a CSV of…»): a make verb
/// and the kind's name, and nothing that makes it a program, a page or an app that only reads one
/// (live 2026-11-30: the SRT a job wrote reached the chat only inside the ZIP).
pub fn asked_documents(request: &str) -> Vec<&'static str> {
    use earendel_core::developer_intent as di;
    let intent = di::normalize_developer_intent(&json!(request));
    if intent.trim_end().ends_with('?') {
        return Vec::new();
    }
    let make = pycompat::pyre!(concat!(
        r"\b(?:make|create|generate|write|produce|export|give\s+me|i\s+(?:want|need)|",
        r"fammi|fai|crea|creami|genera|generami|scrivi|scrivimi|prepara|preparami|produci|esporta|voglio|vorrei)\b"), pycompat::re::I);
    let program = pycompat::pyre!(concat!(
        r"\b(?:script|programm\w*|program|tool|strumento|app|apps|applicazion\w*|page|pagina|web|website|sito|server|api|",
        r"converter|convertitore|parser|cli|reads?|legge|leggere)\b"), pycompat::re::I);
    if !make.is_search(&intent) || program.is_search(&intent) {
        return Vec::new();
    }
    // A kind named by its proper name counts too («a Jupyter notebook» is an .ipynb).
    let named = di::named_text_kind(request);
    DOCUMENTS.iter().map(|(ext, _)| *ext).filter(|ext| named == Some(*ext) || pycompat::pyre!(r"[A-Za-z0-9]+", pycompat::re::I).finditer(&intent).iter().any(|w| w.as_str().eq_ignore_ascii_case(ext))).collect()
}

/// Whether the files a job handed over are what the request asked for: a picture, a sound, a video, a
/// data file or a named document. Then they are the result and the program that wrote them is a detail.
pub fn file_asked(request: &str) -> bool {
    earendel_core::developer_intent::asks_for_program_made_file(request) || !asked_documents(request).is_empty()
}

/// The delivered files (project paths) of a kind the request asks to be made ([`asked_documents`]).
pub fn named_documents(files: &Value, request: &str) -> Vec<String> {
    let kinds = asked_documents(request);
    if kinds.is_empty() {
        return Vec::new();
    }
    list(files)
        .iter()
        .filter_map(Value::as_str)
        .filter(|p| !p.starts_with("build/") && !p.split('/').any(|part| part.starts_with('.')))
        .filter(|p| p.rsplit_once('.').is_some_and(|(_, ext)| kinds.iter().any(|k| k.eq_ignore_ascii_case(ext))))
        .map(str::to_string)
        .collect()
}

/// The project's one source file, when it has only one (a script, a page): handed over as itself, the ZIP
/// in the details. None for a project of several files, which stays one ZIP. The project's memory
/// (`ARC.md`, written by the host after each job) is no source of the person's (rc.18 walk, 2026-12-10:
/// Orione's second job handed over progetto.zip with ARC.md and orione.py, where the first handed orione.py).
pub fn single_source(files: &Value) -> Option<String> {
    let sources: Vec<&str> = list(files)
        .iter()
        .filter_map(Value::as_str)
        .filter(|p| !p.starts_with("build/") && !p.split('/').any(|part| part.starts_with('.')))
        .filter(|p| *p != earendel_core::developer_memory::FILE)
        .collect();
    match sources.as_slice() {
        [one] => Some(one.to_string()),
        _ => None,
    }
}

/// A document's content type by its name; plain text for any other.
pub fn document_type(name: &str) -> &'static str {
    let ext = name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default();
    match ext.as_str() {
        "html" | "htm" => "text/html",
        "svg" => "image/svg+xml",
        _ => DOCUMENTS.iter().find(|(e, _)| *e == ext).map_or("text/plain", |(_, t)| t),
    }
}

/// A handed-over document's facts: its name, its kind and its size.
pub fn document_fact(name: &str, data: &[u8]) -> String {
    let kind = name.rsplit_once('.').map(|(_, e)| e.to_ascii_uppercase()).unwrap_or_else(|| pick("file", "file").to_string());
    format!("{name} ({kind}, {})", size_text(data.len()))
}
