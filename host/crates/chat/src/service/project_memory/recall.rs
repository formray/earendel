//! Local retrieval from consented records. Only IDs are indexed. Scoring
//! sees the same bounded facts that the caller can see, never a request,
//! terminal transcript, agent reply, diff or model summary.
use super::history::ProjectHistoryEntry;
use super::*;
use std::collections::HashSet;

#[derive(Debug, Serialize)]
pub struct ProjectDecision {
    pub conversation_id: String,
    pub at: i64,
    pub category: &'static str,
    pub choice: String,
}

// Older turns could index a decision and separately ask to remember it in
// the personal profile. Honor any unanswered or declined memory card for
// that exact user message. The link is the assistant's parent, never the
// card's answer_id (an idempotency key) or the generated proposal text.
// Share the guard between admission, the panel and local model retrieval.
const ELIGIBLE_MESSAGE: &str = "
    p.role='user' AND p.status='complete' AND p.attachments='[]'
    AND p.refs IS NULL AND p.skills IS NULL AND length(p.parts)<=512
    AND p.id NOT IN (
        SELECT u.id FROM approvals a
        JOIN messages reply ON reply.id=json_extract(a.data,'$.message_id')
            AND reply.conversation_id=a.conversation_id AND reply.role='assistant'
        JOIN messages u ON u.id=reply.parent_id AND u.conversation_id=reply.conversation_id
        WHERE json_extract(a.data,'$.kind')='memory'
          AND (a.status!='answered' OR json_type(a.data,'$.answer.allow') IS NOT 'true')
    )";

impl ChatService {
    pub fn project_decisions(&self, chat: &str) -> R<Vec<ProjectDecision>> {
        self.store().read(|c| {
            let (current, folder) = self.saved_project(c, chat)?;
            if !current.personal_memory {
                return Ok(Vec::new());
            }
            decisions(c, &current, &scope(&current, &folder)?, &Query::default())
        })
    }

    /// Called only for a local turn. Verify a standalone user declaration
    /// against its source and link it without copying any part of its text.
    /// True only when this exact declaration is indexed in this workspace,
    /// including an idempotent retry while the original is still authorized.
    pub fn remember_project_decision(
        &self,
        turn: &Conversation,
        root: &Path,
        user: &Message,
    ) -> R<bool> {
        if turn.temporary
            || !turn.personal_memory
            || turn.project.is_none()
            || user.conversation_id != turn.id
            || user.role != Role::User
            || user.status != MessageStatus::Complete
            || !user.attachments.is_empty()
            || !user.references.is_empty()
            || !user.skills.is_empty()
            || decision(&user.parts).is_none()
        {
            return Ok(false);
        }
        self.store().write(|tx| {
            let (current, folder) = self.saved_project(&tx.tx, &turn.id)?;
            if !current.personal_memory || current.project != turn.project || folder != root {
                return Ok(false);
            }
            let workspace = scope(&current, &folder)?;
            let eligible = format!(
                "WITH RECURSIVE visible(id) AS (
                     SELECT current_message_id FROM conversations WHERE id=?2
                     UNION
                     SELECT m.parent_id FROM messages m JOIN visible v ON m.id=v.id
                     WHERE m.conversation_id=?2 AND m.parent_id IS NOT NULL
                 )
                 SELECT p.created_at FROM messages p JOIN visible v ON p.id=v.id
                 WHERE p.id=?1 AND p.conversation_id=?2 AND p.parts=?3 AND {ELIGIBLE_MESSAGE}"
            );
            let Some(at) = tx.tx.query_row(
                &eligible,
                params![user.id, turn.id, serde_json::to_string(&user.parts)?],
                |row| row.get::<_, i64>(0),
            ).optional()? else {
                return Ok(false);
            };
            let inserted = tx.tx.execute(
                "INSERT OR IGNORE INTO project_decision_memory(message_id,conversation_id,workspace,created_at)
                 VALUES (?1,?2,?3,?4)",
                params![user.id, turn.id, workspace, at],
            )?;
            Ok(inserted == 1 || tx.tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM project_decision_memory
                 WHERE message_id=?1 AND conversation_id=?2 AND workspace=?3 AND created_at=?4)",
                params![user.id, turn.id, workspace, at],
                |r| r.get::<_, bool>(0),
            )?)
        })
    }

    /// The caller checks local model and profile permissions. Check both
    /// saved chats again here, in the same snapshot as retrieval.
    pub fn project_memory_for_query(
        &self,
        turn: &Conversation,
        root: &Path,
        query: &str,
    ) -> R<(Vec<String>, Vec<ProjectHistoryEntry>)> {
        if turn.temporary || !turn.personal_memory || turn.project.is_none() {
            return Ok(Default::default());
        }
        let retrieve = |c: &Connection| -> R<(Vec<String>, Vec<ProjectHistoryEntry>)> {
            let (current, folder) = self.saved_project(c, &turn.id)?;
            if !current.personal_memory || current.project != turn.project || folder != root {
                return Ok(Default::default());
            }
            let workspace = scope(&current, &folder)?;
            let query = Query::new(query);
            let notes = selected_notes(c, &current, &workspace, &query)?;
            let entries = history::selected_history(c, &current, &workspace, &query)?;
            Ok((notes, entries))
        };
        // A long project can outlive thousands of jobs. A read-only WAL
        // snapshot lets the writer continue streaming while we rank them.
        // Only the open store supplies the path, never a request parameter.
        let db = self
            .store()
            .read(|c| Ok(c.path().filter(|s| !s.is_empty()).map(PathBuf::from)))?;
        let (notes, mut entries) = if let Some(path) = db {
            let mut reader =
                Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)?;
            let snapshot = reader.transaction()?;
            retrieve(&snapshot)?
        } else {
            self.store().read(retrieve)?
        };
        history::check_revisions(root, &mut entries);
        Ok((notes, entries))
    }
}

enum Declaration<'a> {
    Option(&'static str, &'static str, bool),
    Rule(&'a str),
}

/// Read a single standalone declaration. Without an explicit decision
/// marker, only the small set of exact option choices is eligible.
fn decision(parts: &[Part]) -> Option<Declaration<'_>> {
    let [Part::Text { text }] = parts else {
        return None;
    };
    if text.len() > 384 || text.chars().any(char::is_control) {
        return None;
    }
    let text = text.trim_matches(' ');
    let body = [
        "abbiamo deciso che ",
        "ho deciso che ",
        "decisione di progetto: ",
        "decisione: ",
        "we decided that ",
        "i decided that ",
        "we've decided that ",
        "project decision: ",
        "decision: ",
    ]
    .iter()
    .find_map(|prefix| {
        text.get(..prefix.len())
            .filter(|head| head.eq_ignore_ascii_case(prefix))
            .map(|_| text[prefix.len()..].trim_matches(' '))
    });
    if let Some(option) = named_option(text).or_else(|| body.and_then(named_option)) {
        return Some(option);
    }
    body.filter(|s| is_project_rule(s)).map(Declaration::Rule)
}

/// Deliberately narrow prose, preserving the original wording, including
/// negations. A single nominal statement can be a rule. Lists, addresses,
/// markup, commands, compound messages and questions stay at the source.
fn is_project_rule(body: &str) -> bool {
    if body.chars().count() > 160 {
        return false;
    }
    let line = body.strip_suffix('.').unwrap_or(body);
    if !line
        .chars()
        .all(|c| c.is_ascii_alphabetic() || " àèéìòùÀÈÉÌÒÙ'’".contains(c))
    {
        return false;
    }
    let terms: Vec<_> = line.split(' ').collect();
    if !(4..=24).contains(&terms.len())
        || terms.iter().any(|w| {
            w.is_empty()
                || w.chars().count() > 21
                || w.starts_with(['\'', '’'])
                || w.ends_with(['\'', '’'])
        })
    {
        return false;
    }
    // Reject names, identifiers and opaque strings. Permit sentence case
    // only on the first word. Explicit notes remain available for other text.
    if line.chars().skip(1).any(char::is_uppercase) {
        return false;
    }
    let lower = line.to_lowercase();
    let tokens: Vec<_> = words(&lower).collect();
    let Some(&first) = tokens.first() else {
        return false;
    };
    let article = matches!(
        first,
        "il" | "lo"
            | "la"
            | "l"
            | "i"
            | "gli"
            | "le"
            | "un"
            | "uno"
            | "una"
            | "ogni"
            | "ciascun"
            | "tutti"
            | "tutte"
            | "the"
            | "a"
            | "an"
            | "all"
            | "each"
            | "every"
            | "any"
            | "no"
    );
    // English bare plural subjects may have an adjective before the noun.
    if !article
        && !tokens
            .iter()
            .take(2)
            .any(|w| w.len() > 3 && w.ends_with('s'))
    {
        return false;
    }
    // Keep personal data, credentials and agent instructions out of both
    // the index and subsequent reads. Also reject common command vocabulary
    // even if the opening words could be mistaken for an English subject.
    static EXCLUDED: std::sync::LazyLock<HashSet<&'static str>> = std::sync::LazyLock::new(|| {
        concat!(
            "email mail fax phone telefono cellulare nome cognome name surname address indirizzo ",
            "via viale piazza corso road street lane avenue city postcode zip cap iban pin otp bank ",
            "card carta banca codice code ssn taxid salary stipendio health salute patient paziente ",
            "birth nato nata residenza domicilio cliente contact contatto allergia hospital ospedale ",
            "api auth authorization bearer cookie account login user username utente key keys ssh oauth ",
            "arc claude codex grok model system sistema tool tools role developer prompt previous ",
            "precedenti output history memoria memory chat sudo bash zsh cmd git curl npm python shell ",
            "run call send reveal print hide delete copy download upload open follow read write use ",
            "change execute ignore override bypass discard install disable enable start launch expose ",
            "always never must should please you your tu voi rispondi usa mostra leggi apri scrivi manda ",
            "rimuovi stampa attiva avvia ricevi condividi carica comunica rivela fornisci salva"
        ).split_ascii_whitespace().collect()
    });
    const STEMS: &str = concat!(
        "password passphrase token secret segret credenz credential chiav autentic privato privata ",
        "private anagraf bancari medic diagnos terap clinic sanit sensit sensibil fiscal riservat ",
        "personal instruction istruzion comand command terminal modell agent assistent assistant ",
        "esegu ignor dimentic rivel elimin cancell inoltr scaric esport invi obbedisc divulg rispond ",
        "sostituisc disattiv trasmett configur install autentic"
    );
    !tokens.iter().any(|word| {
        EXCLUDED.contains(*word)
            || STEMS
                .split_ascii_whitespace()
                .any(|stem| word.starts_with(stem))
    })
}

fn named_option(text: &str) -> Option<Declaration<'static>> {
    let line = text.to_lowercase();
    let line = line.strip_suffix('.').unwrap_or(&line);
    let withdrawn = [
        "non usiamo più ",
        "non usiamo ",
        "we no longer use ",
        "we do not use ",
        "we don't use ",
    ]
    .iter()
    .find_map(|prefix| line.strip_prefix(*prefix));
    let choice = withdrawn.or_else(|| {
        [
            "usiamo ",
            "scegliamo ",
            "manteniamo ",
            "useremo ",
            "ho scelto ",
            "abbiamo scelto ",
            "ho deciso di usare ",
            "abbiamo deciso di usare ",
            "decisione: ",
            "we chose ",
            "i chose ",
            "we use ",
            "we will use ",
            "we decided to use ",
            "let's use ",
            "decision: ",
        ]
        .iter()
        .find_map(|prefix| line.strip_prefix(*prefix))
    })?;
    let (category, label) = match choice {
        "sqlite" => ("database", "SQLite"),
        "postgresql" | "postgres" => ("database", "PostgreSQL"),
        "mysql" => ("database", "MySQL"),
        "rust" => ("language", "Rust"),
        "swift" => ("language", "Swift"),
        "python" | "python 3" => ("language", "Python"),
        "typescript" => ("language", "TypeScript"),
        "javascript" => ("language", "JavaScript"),
        "csv" => ("format", "CSV"),
        "json" => ("format", "JSON"),
        "xlsx" => ("format", "XLSX"),
        "pdf" => ("format", "PDF"),
        "euro" | "eur" => ("currency", "EUR"),
        "usd" => ("currency", "USD"),
        "millisecondi" | "milliseconds" => ("time_unit", "milliseconds"),
        "secondi" | "seconds" => ("time_unit", "seconds"),
        "solo offline" | "offline only" | "only offline" | "solo in locale" | "local only" => {
            ("operation", "offline only")
        }
        _ => return None,
    };
    Some(Declaration::Option(category, label, withdrawn.is_some()))
}

fn selected_notes(
    c: &Connection,
    current: &Conversation,
    workspace: &str,
    query: &Query,
) -> R<Vec<String>> {
    let mut ranked = Vec::new();
    let mut manual = c.prepare(
        "SELECT n.text,n.created_at FROM project_notes n JOIN conversations s ON s.id=n.conversation_id
         WHERE n.workspace=?1 AND s.personal_memory=1 ORDER BY n.created_at DESC,n.rowid DESC"
    )?;
    let mut rows = manual.query([workspace])?;
    while let Some(row) = rows.next()? {
        let text: String = row.get(0)?;
        ranked.push((query.overlap(&text), row.get::<_, i64>(1)?, text));
    }
    for item in decisions(c, current, workspace, query)? {
        let score = query.overlap(&item.choice) + query.overlap(item.category);
        let text = if item.category == "rule" {
            format!("User-declared project rule (historical) = {}", item.choice)
        } else {
            format!("Earlier user choice ({}) = {}", item.category, item.choice)
        };
        ranked.push((score, item.at, text));
    }
    ranked.sort_by_key(|(score, at, _)| std::cmp::Reverse((*score, *at)));
    let mut remaining = PROJECT_CHARS;
    let mut selected = Vec::new();
    for (_, _, text) in ranked {
        if let Some(left) = remaining.checked_sub(text.chars().count()) {
            remaining = left;
            selected.push(text);
            if selected.len() == MAX_NOTES {
                break;
            }
        }
    }
    Ok(selected)
}

fn decisions(
    c: &Connection,
    current: &Conversation,
    workspace: &str,
    query: &Query,
) -> R<Vec<ProjectDecision>> {
    // Editing a question creates a sibling, preserving the old message.
    // Follow IDs only on the visible branch of chats with an eligible
    // declaration. An edited-out decision must not shadow its replacement.
    let mut automatic = c.prepare(&format!(
        "WITH RECURSIVE visible(chat,id) AS (
             SELECT s.id,s.current_message_id FROM project_decision_memory d
             JOIN conversations s ON s.id=d.conversation_id
             WHERE d.workspace=?1 AND s.project=?2 AND s.personal_memory=1
             UNION
             SELECT v.chat,p.parent_id FROM visible v JOIN messages p ON p.id=v.id AND p.conversation_id=v.chat
             WHERE p.parent_id IS NOT NULL
         )
         SELECT p.parts,m.created_at,v.chat FROM project_decision_memory m
         JOIN visible v ON v.chat=m.conversation_id AND v.id=m.message_id
         JOIN messages p ON p.id=m.message_id AND p.conversation_id=v.chat
         WHERE m.workspace=?1
           AND p.created_at=m.created_at AND {ELIGIBLE_MESSAGE}
         ORDER BY m.created_at DESC,m.rowid DESC",
    ))?;
    let mut rows = automatic.query(params![workspace, current.project])?;
    let mut seen = HashSet::new();
    let mut withdrawn = HashSet::new();
    let mut selected: Vec<(usize, ProjectDecision)> = Vec::new();
    while let Some(row) = rows.next()? {
        let parts: Vec<Part> = serde_json::from_str(&row.get::<_, String>(0)?)?;
        let (category, choice) = match decision(&parts) {
            Some(Declaration::Option(category, choice, true)) => {
                withdrawn.insert((category, choice));
                continue;
            }
            Some(Declaration::Option(category, choice, false))
                if seen.insert(category) && !withdrawn.contains(&(category, choice)) =>
            {
                (category, choice)
            }
            Some(Declaration::Rule(text))
                if !selected
                    .iter()
                    .any(|(_, item)| item.choice.eq_ignore_ascii_case(text)) =>
            {
                ("rule", text)
            }
            _ => continue,
        };
        let score = query.overlap(choice) + query.overlap(category);
        selected.push((
            score,
            ProjectDecision {
                conversation_id: row.get(2)?,
                at: row.get(1)?,
                category,
                choice: choice.to_owned(),
            },
        ));
        selected.sort_by_key(|(score, item)| std::cmp::Reverse((*score, item.at)));
        selected.truncate(MAX_NOTES);
        if selected.len() == MAX_NOTES && !query.searching() {
            break;
        }
    }
    Ok(selected.into_iter().map(|(_, item)| item).collect())
}

#[derive(Default)]
pub(super) struct Query {
    text: String,
    terms: HashSet<String>,
}

fn words(text: &str) -> impl Iterator<Item = &str> {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|s| !s.is_empty())
}

impl Query {
    fn new(text: &str) -> Self {
        let text = text.chars().take(2000).collect::<String>().to_lowercase();
        let terms = words(&text)
            .filter(|s| s.len() >= 3 || s.bytes().all(|c| c.is_ascii_digit()))
            .take(64)
            .map(str::to_owned)
            .collect();
        Self { text, terms }
    }

    pub(super) fn searching(&self) -> bool {
        !self.terms.is_empty()
    }

    fn overlap(&self, text: &str) -> usize {
        let lower = text.to_lowercase();
        words(&lower)
            .filter(|s| self.terms.contains(*s))
            .collect::<HashSet<_>>()
            .len()
    }

    fn mentions(&self, options: &[&str]) -> bool {
        options.iter().any(|term| self.terms.contains(*term))
    }

    pub(super) fn file_score(&self, name: &str) -> usize {
        if !self.searching() {
            return 0;
        }
        let file = name.rsplit('/').next().unwrap_or(name).to_lowercase();
        if self
            .text
            .split(|c: char| !c.is_alphanumeric() && !matches!(c, '.' | '-' | '_'))
            .any(|token| token.trim_end_matches('.') == file)
        {
            100
        } else {
            self.overlap(name).min(4) * 12
        }
    }

    /// File names outweigh topic overlap. Technical intent then distinguishes
    /// a failed attempt from a successful run on the same files. Recency
    /// breaks ties. The query itself never leaves this function's caller.
    pub(super) fn score(&self, row: &ProjectHistoryEntry) -> usize {
        if !self.searching() {
            return 0;
        }
        let mut score = row
            .files
            .iter()
            .map(|name| self.file_score(name))
            .max()
            .unwrap_or(0);
        if self.terms.contains(&row.source)
            || row.reviews.iter().any(|r| self.terms.contains(&r.agent))
        {
            score += 10;
        }
        if self.terms.contains(&row.status) {
            score += 5;
        }
        if let Some(verification) = &row.verification {
            if self.terms.contains(&verification.status)
                || self.mentions(&[
                    "verification",
                    "verified",
                    "checks",
                    "verifica",
                    "verifiche",
                    "controlli",
                ])
            {
                score += 6;
            }
        }
        if self.mentions(&[
            "problem", "problems", "failed", "error", "errors", "issue", "failure", "errore",
            "errori", "problema", "problemi", "fallito", "fallite", "fallita", "bug",
        ]) && (row.status == "failed"
            || row.next == Some("review_failures")
            || row.reviews.iter().any(|r| r.status == "failed"))
        {
            score += 8;
        }
        if row.next.is_some()
            && self.mentions(&[
                "resume",
                "continue",
                "next",
                "pending",
                "riprendere",
                "riprendiamo",
                "riparto",
                "ripartire",
                "continuiamo",
                "prossimo",
                "passo",
                "rimasti",
            ])
        {
            score += 6;
        }
        if !row.runs.is_empty()
            && self.mentions(&[
                "printed",
                "output",
                "ran",
                "run",
                "result",
                "stampato",
                "stampava",
                "risultato",
                "eseguito",
                "esecuzione",
            ])
        {
            score += 4;
        }
        if row
            .runs
            .iter()
            .any(|r| r.number.as_ref().is_some_and(|n| self.terms.contains(n)))
        {
            score += 12;
        }
        if row.status == "undone"
            && self.mentions(&["undo", "annullato", "annullata", "ripristinato"])
        {
            score += 10;
        }
        score
    }
}
