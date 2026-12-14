//! What Arc's turn puts in front of the model besides the conversation (port of the parts of
//! `scripts/context_budget.py` that Earendel's own chat calls): the prompt's budget and the refusal
//! of a request that does not fit (`estimate_*`, `compact_repetitions`, `fit_messages`), how each
//! attached document or table is shown (`choose`, `figures_note` and their notes), and the reminders
//! that close the person's turn (`message_language`, the table reminder). Open WebUI's glue in that
//! file (its metadata, file records, skill contracts, job views, web progress) has no caller here;
//! the list is in docs/0.5.0/chat-protocol-progress.md.

use crate::tabular;
use earendel_i18n::tr;
use pycompat::pyre;
use serde_json::Value;

/// What an image costs in the estimate.
pub const IMAGE_RESERVE: usize = 4096;
/// A request that does not fit even with its repetitions folded.
pub const TOO_LONG: &str = "Questa richiesta supera il contesto disponibile. La conversazione originale \
è conservata: apri una nuova chat con i passaggi necessari oppure allega il \
testo come documento. Non ho eliminato parti della domanda per rispondere.";
pub const REPEATED: &str = " [Ripetizione consecutiva identica: {} volte.]\n";

/// The prompt's room in a window of `context` tokens: the reply's reserve and the template's room
/// set aside. Counted in UTF-8 bytes, more than tokens, so a prompt within it always fits.
pub fn prompt_budget(context: usize) -> usize {
    context - (4096).min(context / 4) - 1024
}

/// UTF-8 bytes of a string; of anything else, of its compact JSON.
pub fn estimate_text(value: &Value) -> usize {
    match value {
        Value::Null => 0,
        Value::String(s) => s.len(),
        v => serde_json::to_string(v).map_or(0, |s| s.len()),
    }
}

pub fn estimate_messages(messages: &[Value]) -> usize {
    let mut total = 0;
    for message in messages {
        let Some(fields) = message.as_object() else {
            total += estimate_text(message);
            continue;
        };
        total += 16;
        for (key, value) in fields {
            match (key.as_str(), value) {
                ("content", Value::Array(parts)) => {
                    for part in parts {
                        let image = matches!(part["type"].as_str(), Some("image" | "image_url" | "input_image"));
                        total += if image { IMAGE_RESERVE } else { estimate_text(part) };
                    }
                }
                // Ollama's form: a message's photos beside its text (the chat's rule b, 2026-12-11).
                ("images", Value::Array(images)) => total += images.len() * IMAGE_RESERVE,
                _ => total += estimate_text(value),
            }
        }
    }
    total
}

/// The same complete sentence said four or more times in a row, over 200 characters, said once with
/// its count. Code, indented text and anything that is not plain prose are never rewritten.
pub fn compact_repetitions(text: &str) -> String {
    if !pyre!(r"[\w .,!?'’\n–—-]+").is_fullmatch(text) || pyre!(r"(?m)^(?:    |\t)").is_search(text) {
        return text.to_string();
    }
    let chunks: Vec<&str> = pyre!(r"[^.!?\n]+[.!?\n]+\s*|[^.!?\n]+$").finditer(text).iter().map(|m| m.as_str()).collect();
    if chunks.concat() != text {
        return text.to_string();
    }
    let sentence = pyre!(r"[^\W\d_]+(?: [^\W\d_]+)+[.!?]");
    let mut result = String::new();
    let mut i = 0;
    while i < chunks.len() {
        let mut end = i + 1;
        while end < chunks.len() && chunks[end] == chunks[i] {
            end += 1;
        }
        let count = end - i;
        if count >= 4 && chunks[i].chars().count() * count > 200 && sentence.is_fullmatch(chunks[i].trim()) {
            result.push_str(chunks[i].trim_end());
            result.push_str(&tr(REPEATED).replacen("{}", &count.to_string(), 1));
        } else {
            result.push_str(&chunks[i..end].concat());
        }
        i = end;
    }
    if result.chars().count() < text.chars().count() {
        result
    } else {
        text.to_string()
    }
}

/// The messages within `budget` with `extra` bytes besides (the tools' schemas): as they are when
/// they fit, else with the repetitions of Arc's earlier answers folded; never a part of the
/// question cut. Err: the request does not fit (TOO_LONG, in Earendel's language).
pub fn fit_messages(messages: &[Value], extra: usize, budget: usize) -> Result<(Vec<Value>, bool), String> {
    if estimate_messages(messages) + extra <= budget {
        return Ok((messages.to_vec(), false));
    }
    let mut changed = false;
    let fitted: Vec<Value> = messages
        .iter()
        .map(|m| match (m["role"].as_str(), m["content"].as_str()) {
            (Some("assistant"), Some(content)) if m.get("tool_calls").is_none() && m.get("function_call").is_none() => {
                let folded = compact_repetitions(content);
                changed |= folded != content;
                let mut m = m.clone();
                m["content"] = Value::String(folded);
                m
            }
            _ => m.clone(),
        })
        .collect();
    if estimate_messages(&fitted) + extra > budget {
        return Err(tr(TOO_LONG).to_string());
    }
    Ok((fitted, changed))
}

// --- The language of the person's message ---------------------------------------------------

/// In the English app, the line that settles a message showing no language.
pub const LANGUAGE_LINE_EN: &str = "If the language of the request is not clear, answer in English.";
pub const ANSWER_IN_ENGLISH: &str = "\n\n[Earendel: answer in English.]";
pub const ANSWER_IN_ITALIAN: &str = "\n\n[Earendel: rispondi in italiano.]";

/// Only words distinctive to each language: «a», «in», «me», «come», «dove» are Italian too, and
/// «la», «un», «con», «del», «non», «il» Spanish or French.
const ENGLISH_WORDS: &str = "the an is are was were be what how why which who whom when where there this that these those it its \
and or of to on for with from by about at can could would should will do does did please give \
write tell my you your we our they many much calculate explain make";
const ITALIAN_WORDS: &str = "gli è sono era che quale quali chi quando questo questa questi della dei delle dal nel nella \
ti ci puoi potresti dammi scrivi dimmi spiega quanti quante quanto anche più ho hai perché oggi \
molto sempre già";

/// "en" or "it" when the message's own words show it clearly (at least two, more than twice the
/// other's), else None: a number, a name or a third language is left to the app's language.
pub fn message_language(text: &str) -> Option<&'static str> {
    let lower = text.to_lowercase().replace('’', "'");
    let words: Vec<&str> = pyre!(r"[a-zàèéìòù']+").finditer(&lower).iter().map(|m| m.as_str()).collect();
    let count = |list: &str| words.iter().filter(|w| list.split(' ').any(|x| x == **w)).count();
    let (en, it) = (count(ENGLISH_WORDS), count(ITALIAN_WORDS));
    if en.max(it) < 2 || en.max(it) <= 2 * en.min(it) {
        return None;
    }
    Some(if en > it { "en" } else { "it" })
}

/// The reminder that closes the person's turn with their message's language, None when it shows none.
pub fn language_reminder(text: &str) -> Option<&'static str> {
    message_language(text).map(|l| if l == "en" { ANSWER_IN_ENGLISH } else { ANSWER_IN_ITALIAN })
}

// --- Attached documents and tables ------------------------------------------------------------

/// A file this small goes whole (final25: every file went whole, 16.6 thousand tokens, first word at
/// 255 s; a small one is exact and fast).
pub const SMALL_FILE_CHARS: usize = 24_000;
/// While a large file is still being indexed, the answer comes from this much of its start.
pub const FIRST_PAGES_CHARS: usize = 16_000;
/// Up to this size a text that fits goes whole whatever the question (final27m: about 50 thousand
/// tokens, near a minute of prefill on Heavy, cached for the follow-ups); past it, it is searched.
pub const WHOLE_FILE_CHARS: usize = 160_000;
/// A table's own text is read up to this size; past it its figures would be wrong totals.
pub const TABLE_CHARS: usize = 4_000_000;
/// A larger table goes as its header and first rows, about 2,000 tokens (final28f: 177,615 tokens,
/// no answer in 10 min).
pub const TABLE_SAMPLE_CHARS: usize = 6_000;

pub const ATTACHED_NOTE: &str = "<earendel>A document is attached to this message: its text is in front of you or searchable with \
search_document. Answer from it; never ask the person to attach it or paste it again.</earendel>";
pub const READING_LINE: &str = "Sto ancora leggendo il documento: rispondo dalle prime pagine.";
pub const PARTIAL_LINE: &str = "Ho letto solo le parti pertinenti del documento.";
pub const PARTIAL_NOTE: &str = "<earendel>Hai davanti solo una parte di un documento allegato. Inizia la risposta esattamente \
con questa frase: «{}»</earendel>";
pub const QUERY_NOTE: &str = "<earendel>Each attached table is described by its card: columns, types, ranges and first rows; its \
other rows are not in front of you. For any total, count, ranking, filter or date bucket call query_table \
with one SQL SELECT over all rows and answer only from its exact result, saying which query gave it. \
Never estimate from the first rows. If query_table fails or is not available, say plainly that the \
table could not be queried and give no figure.</earendel>";
pub const UNPREPARED_LINE: &str = "Non riesco a preparare la tabella";
pub const UNPREPARED_NOTE: &str = "<earendel>Non è stato possibile preparare una tabella allegata. Inizia la risposta con questa frase esatta, \
usando il motivo indicato nell’allegato: «{}: <motivo>». Non dare cifre tratte dalla tabella.</earendel>";
pub const UNKNOWN_REASON: &str = "motivo sconosciuto";
/// At the end of the person's message on a table turn: local models weigh the turn's last words far
/// more than a system note (final28i: totals written without calling query_table).
pub const TABLE_REMINDER: &str = "\n\n[Earendel: le righe della tabella allegata non sono qui. Per ogni cifra chiama query_table \
con una SELECT e rispondi solo dal suo risultato; se c'è una colonna di valuta, filtra o raggruppa per valuta.]";
/// An open question cites several figures: each from its own query (final28k).
pub const OPEN_REMINDER: &str = " [Per una domanda aperta: una query per ogni cifra che citerai, raggruppata come la frase la presenta \
(un totale per cliente: GROUP BY cliente; una singola fattura: dillo), e la valuta della riga.]";

/// Whether the question is about the whole document (a summary, a count or a total, every row, a
/// comparison) rather than one point in it: three retrieved pieces answer those wrong and sure.
pub fn asks_whole_document(question: &str) -> bool {
    pyre!(
        r"\b(?:riassum\w*|riassunt\w*|sintes\w*|sommari\w*|panoramic\w*|quant[ie]|cont\w*\s+(?:le|i|gli|quant)\w*|total\w*|somm[ae]|media|medie|elenc\w*\s+(?:tutt|ogni)\w*|tutt[ie]|ogni|ciascun\w*|confront\w*|differenz\w*|summar\w*|overview|how\s+many|count|total|sum|average|every|all\s+the|compare\w*|differences?)\b",
        pycompat::re::I
    )
    .is_search(question)
}

/// Whether an open question (insights, advice, an analysis, a summary) is asked.
pub fn open_question(question: &str) -> bool {
    pyre!(
        r"\b(insight\w*|consigl\w*|analisi|analizz\w*|suggeriment\w*|suggeris\w*|cosa\s+not\w*|strategi\w*|priorit\w*|riassun\w*|advice|recommend\w*|analy[sz]\w*|summar\w*)\b",
        pycompat::re::I
    )
    .is_search(question)
}

/// Each file's share of the prompt: half of it, split among the files.
pub fn share(budget: usize, count: usize) -> usize {
    budget / (2 * count.max(1))
}

/// Whether a text fits its share in characters and in UTF-8 bytes.
pub fn fits_whole(content: &str, share: usize) -> bool {
    content.chars().count() <= share && content.len() <= share
}

/// At most `bytes` UTF-8 bytes of `text`, never a character cut.
pub fn within_bytes(text: &str, bytes: usize) -> &str {
    if text.len() <= bytes {
        return text;
    }
    let mut end = bytes;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

/// A text's first pages within a file's share.
pub fn first_pages(text: &str, share: usize) -> &str {
    within_bytes(first_chars(text, FIRST_PAGES_CHARS), share)
}

fn first_chars(text: &str, chars: usize) -> &str {
    text.char_indices().nth(chars).map_or(text, |(i, _)| &text[..i])
}

/// Where a file's index stands (`Attachment.text_status`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Index {
    /// Not indexed (not readable, or not yet queued).
    None,
    Pending,
    Ready,
    Failed,
}

/// One attached file as the turn knows it.
pub struct FileIn<'a> {
    pub name: &'a str,
    /// Its extracted text; None when unreadable.
    pub content: Option<&'a str>,
    /// A CSV's or TSV's own text (TABLE_CHARS at most), None otherwise.
    pub original: Option<&'a str>,
    pub index: Index,
    /// Whether the host's table engine can open it (a table name with stored bytes).
    pub table: bool,
}

/// How one file goes in front of the model.
#[derive(Debug, Clone, PartialEq)]
pub enum Shown {
    /// Its whole text.
    Whole(String),
    /// Its start, while its index is built or after it failed.
    FirstPages(String),
    /// Searched: the passages its index finds for the question.
    Searched,
    /// A table's card from the host's engine (its rows are queried).
    Card(String),
    /// A table the host could not prepare, with the reason.
    Unprepared(String),
    /// A table's own text, whole or its first rows.
    Table(String),
    /// Nothing readable.
    Nothing,
}

#[derive(Debug, Default)]
pub struct Chosen {
    pub shown: Vec<Shown>,
    /// A file answered from its first pages while its index is built.
    pub reading: bool,
    /// A whole-document question answered from parts.
    pub partial: bool,
    pub cards: usize,
    pub unprepared: usize,
    pub tables: Vec<tabular::Figures>,
}

/// Each file as the answer should read it (`choose_file_context`). `card(i)` asks the host's table
/// engine for the card of file `i` (`{ok, card_text}` or `{ok: false, reason, detail}`), None when
/// it does not answer in time.
pub fn choose(files: &[FileIn], question: &str, budget: usize, card: &dyn Fn(usize) -> Option<Value>) -> Chosen {
    let whole = asks_whole_document(question);
    let share = share(budget, files.len());
    let mut out = Chosen::default();
    for (i, f) in files.iter().enumerate() {
        let small = f.original.is_some_and(|o| o.chars().count() <= SMALL_FILE_CHARS && o.len() <= share);
        if f.table && !small {
            match card(i) {
                Some(c) if c["ok"] == true && c["card_text"].as_str().is_some_and(|t| !t.is_empty()) => {
                    out.cards += 1;
                    out.shown.push(Shown::Card(c["card_text"].as_str().unwrap_or_default().to_string()));
                    continue;
                }
                Some(c) if c["ok"] == false => {
                    let reason = c["detail"].as_str().filter(|s| !s.is_empty()).or(c["reason"].as_str().filter(|s| !s.is_empty()));
                    let reason: String = reason.map_or_else(|| tr(UNKNOWN_REASON).to_string(), str::to_string).chars().take(300).collect();
                    out.unprepared += 1;
                    out.shown.push(Shown::Unprepared(format!("{}: {reason}", tr(UNPREPARED_LINE))));
                    continue;
                }
                _ => {}
            }
        }
        if let Some(original) = f.original.filter(|o| tabular::delimiter(o).is_some()) {
            if let Some(figures) = tabular::figures(original) {
                out.tables.push(figures);
            }
            let text = if small { original.to_string() } else { tabular::sample(original, TABLE_SAMPLE_CHARS) };
            out.shown.push(Shown::Table(within_bytes(&text, share).to_string()));
            continue;
        }
        let Some(content) = f.content else {
            out.shown.push(Shown::Nothing);
            continue;
        };
        let fits = fits_whole(content, share);
        if fits && (content.chars().count() <= WHOLE_FILE_CHARS || whole || f.index == Index::Failed) {
            out.shown.push(Shown::Whole(content.to_string()));
        } else if f.index == Index::Ready {
            out.partial = true;
            out.shown.push(Shown::Searched);
        } else {
            out.shown.push(Shown::FirstPages(first_pages(content, share).to_string()));
            if f.index == Index::Failed {
                out.partial = true;
            } else {
                out.reading = true;
            }
        }
    }
    out
}

/// The note for an answer from part of a document; fixed words, never a file's name (a name is the
/// uploader's text and it would reach the system message).
pub fn answer_note(chosen: &Chosen) -> Option<String> {
    let line = if chosen.reading {
        tr(READING_LINE)
    } else if chosen.partial {
        tr(PARTIAL_LINE)
    } else {
        return None;
    };
    Some(tr(PARTIAL_NOTE).replacen("{}", line, 1))
}

pub fn unprepared_note() -> String {
    tr(UNPREPARED_NOTE).replacen("{}", tr(UNPREPARED_LINE), 1)
}

/// The table reminder for this question.
pub fn table_reminder(question: &str) -> String {
    let mut out = tr(TABLE_REMINDER).to_string();
    if open_question(question) {
        out.push_str(tr(OPEN_REMINDER));
    }
    out
}

/// A label from the table reaches the system message only when it is a short plain word or phrase:
/// it is the uploader's text.
fn label(text: &str, fallback: String) -> String {
    if pyre!(r"^[\w .,'’/€%()+-]{1,40}$").is_match(text) {
        text.to_string()
    } else {
        fallback
    }
}

pub const FIGURES_CHARS: usize = 4000;

/// The system note with each attached table's exact figures (final27f/g: two models gave wrong
/// yearly totals of a CSV as computed from the file).
pub fn figures_note(tables: &[tabular::Figures]) -> Option<String> {
    if tables.is_empty() {
        return None;
    }
    let mut lines = vec!["<earendel>Exact figures computed by Earendel from the attached tables. For any total, sum or count \
over a table use these numbers as they are: answer from them directly, without calling \
search_document, and do not add up rows yourself; quote each figure exactly as listed, never as \
more or less than it. For a total not listed here (rows over a number, before a date, with a \
value), call search_document once per total with the numeric column's name as text and `where` \
holding the conditions, and answer from its exact totals. For an average, a monthly figure or any \
other figure not listed here, call query_table with a SELECT over every row and answer from its result."
        .to_string()];
    for (number, table) in tables.iter().enumerate() {
        let names: Vec<(String, String)> = table.columns.iter().enumerate().map(|(i, c)| (c.clone(), label(c, format!("column {}", i + 1)))).collect();
        let name = |c: &str| names.iter().find(|(k, _)| k == c).map(|(_, v)| v.clone()).unwrap_or_default();
        let amounts = |sums: &[tabular::Total]| sums.iter().map(|t| format!("{} {}", name(&t.column), t.sum)).collect::<Vec<_>>().join(", ");
        let mut block = vec![
            format!("Table {} ({} rows; columns: {})", number + 1, table.rows, names.iter().map(|(_, v)| v.as_str()).collect::<Vec<_>>().join(", ")),
            format!("- all rows: {} ({} rows)", amounts(&table.totals), table.rows),
        ];
        let head = block.len();
        for group in &table.groups {
            let by = group
                .by
                .iter()
                .map(|(c, kind)| if *kind == tabular::Key::Year { format!("year of {}", name(c)) } else { name(c) })
                .collect::<Vec<_>>()
                .join(" and ");
            let items = group
                .values
                .iter()
                .enumerate()
                .map(|(i, v)| {
                    let key = v.key.iter().map(|k| label(k, format!("value {}", i + 1))).collect::<Vec<_>>().join(" ");
                    format!("{key}: {} ({} rows)", amounts(&v.totals), v.rows)
                })
                .collect::<Vec<_>>()
                .join("; ");
            block.push(format!("- by {by}: {items}"));
        }
        while [lines.as_slice(), block.as_slice()].concat().join("\n").chars().count() > FIGURES_CHARS && block.len() > head {
            block.pop();
        }
        lines.extend(block);
    }
    Some(lines.join("\n") + "</earendel>")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_budget_leaves_the_reply_and_the_template_room() {
        assert_eq!(prompt_budget(32768), 32768 - 4096 - 1024);
        assert_eq!(prompt_budget(8192), 8192 - 2048 - 1024);
    }

    #[test]
    fn a_text_is_counted_in_bytes_and_an_image_at_its_reserve() {
        let m = json!([{"role": "user", "content": [{"type": "text", "text": "ciao"}, {"type": "image_url", "image_url": {"url": "x"}}]}]);
        let text = serde_json::to_string(&json!({"type": "text", "text": "ciao"})).unwrap().len();
        assert_eq!(estimate_messages(m.as_array().unwrap()), 16 + 4 + text + IMAGE_RESERVE);
        assert_eq!(estimate_text(&json!("界")), 3);
    }

    /// Live 2026-12-11 (rc.20, rule b): a photo on its message's Ollama `images` was counted as its base64 text,
    /// so a 19 KB picture overflowed Arc Light's 32K window and the chat said the request was too long.
    #[test]
    fn a_photo_in_the_ollama_images_field_is_counted_at_its_reserve() {
        let photo = "A".repeat(200_000);
        let m = json!([{"role": "user", "content": "ciao", "images": [photo, "QUJD"]}]);
        let words = estimate_text(&json!("user")) + estimate_text(&json!("ciao"));
        assert_eq!(estimate_messages(m.as_array().unwrap()), 16 + words + 2 * IMAGE_RESERVE);
    }
}
