//! Memoria: a short profile of who the person is and how they work, read by every chat and job.
//!
//! Like Hermes's USER.md, it is small and the person's own: an entry is written only from what the
//! person said, never from what a model guessed. A message that names the memory ("salva in memoria
//! che …", [`EXPLICIT`]) or the Memoria page writes a confirmed entry. A plain "ricorda che …"
//! ([`PROPOSED`]) may be about this chat only ("ricorda che il file usa il ;"), so it, like anything
//! a model suggests, is only proposed (`pending`) and used once the person confirms it on the page.
//! The whole profile is capped at [`MAX_CHARS`].
//!
//! Each Open WebUI user has their own file, `memory/<key>.json` (0600) in the support folder, where
//! the key is the one of their Projects folder ([`key`]): only a login Open WebUI accepted reads or
//! writes it. The file also holds `prompt`, the profile as the chat reads it: the chat's filter
//! (scripts/context_budget.py) adds it to the system message, after today's date, from the folder
//! `EARENDEL_PERSONAL_MEMORY` names (chat_server), for local models or with `cloud` on. Jobs get
//! [`job_line`] next to their `<today>` line. Every model Earendel runs today is local; a model
//! outside this Mac gets the profile only when the person turned `cloud` on ([`for_model`]).
//!
//! Routes (the native app only, as the Capacità page: `capabilities::refusal` and a login):
//! `GET /earendel/memory`; `POST /earendel/memory/entries` `{"text"}` adds a confirmed entry;
//! `POST /earendel/memory/entries/<id>` `{"text"}` edits one; `DELETE /earendel/memory/entries/<id>`;
//! `POST /earendel/memory/entries/<id>/confirm`; `POST /earendel/memory/pending` `{"text"}` proposes
//! one; `POST /earendel/memory/cloud` `{"on"}`.
//!
//! This is the only memory (founder's decision after live test final26, where Open WebUI's own
//! add_memory kept «uso Zed» outside this page). Open WebUI's memory is off (setup, chat_server);
//! the chat's model proposes an entry with the `ricorda` tool ([`tool_answer`], served by
//! session_search's MCP endpoint), and the rows Open WebUI had kept become proposals once
//! ([`import_open_webui`], run by the setup's pin step).

use crate::language::{tr, trf};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

pub const ROUTE: &str = "/earendel/memory";
/// Earendel's ARC.md: the person's instructions for every project (`<support>/ARC.md`, read by every
/// job, `earendel_job::tool_loop::conversation::system_arc_md`). GET `{text}`, POST `{text}`.
pub const INSTRUCTIONS_ROUTE: &str = "/earendel/memory/instructions";
/// The most ARC.md may hold (the job reads no more).
pub const INSTRUCTIONS_LIMIT: usize = 16 * 1024;

/// GET or POST on [`INSTRUCTIONS_ROUTE`] for `file`: (status, body).
pub fn instructions_answer(file: &Path, method: &str, body: &[u8]) -> (u16, Value) {
    match method {
        "GET" => (200, json!({"text": std::fs::read_to_string(file).unwrap_or_default()})),
        "POST" => {
            let Some(text) = serde_json::from_slice::<Value>(body).ok().and_then(|v| v["text"].as_str().map(str::to_string)) else {
                return (400, json!({"reason": "invalid_instructions"}));
            };
            if text.len() > INSTRUCTIONS_LIMIT {
                return (400, json!({"reason": "instructions_too_long", "limit": INSTRUCTIONS_LIMIT}));
            }
            let pending = file.with_extension("md.pending");
            let written = std::fs::write(&pending, text.as_bytes()).and_then(|_| std::fs::rename(&pending, file));
            match written {
                Ok(()) => (200, json!({"text": text})),
                Err(_) => (500, json!({"reason": "instructions_unwritable"})),
            }
        }
        _ => (405, json!({})),
    }
}
pub const DIR: &str = "memory";
/// The child environment variable that tells the chat's filter where the files are.
pub const ENV: &str = "EARENDEL_PERSONAL_MEMORY";
/// The confirmed profile, in characters (Hermes keeps USER.md near 1,400).
pub const MAX_CHARS: usize = 1500;
pub const ENTRY_CHARS: usize = 300;
/// Proposals waiting for the person, at most.
pub const MAX_PENDING: usize = 10;
/// Seconds after the host reads a chat message in which that chat's `ricorda` tool proposes nothing
/// more: the answer to that message ([`tool_answer`]).
pub const TURN_S: i64 = 300;
/// Openings that ask to keep the rest in the person's memory (at the start of the message, any case).
pub const EXPLICIT: [&str; 8] = [
    "salva in memoria che ", "aggiungi alla memoria che ", "ricorda di me che ", "ricordati di me che ",
    "save to memory that ", "add to my memory that ", "remember about me that ", "memoria: ",
];
/// Openings that ask to remember something, maybe for this chat only: proposed, not kept.
pub const PROPOSED: [&str; 5] = ["ricorda che ", "ricordati che ", "tieni a mente che ", "remember that ", "please remember that "];
/// Words a request may start with before its opening ("D'ora in poi tieni a mente che …", live test
/// final26), each followed by a space or a comma. Longer ones first.
pub const LEAD_INS: [&str; 11] = [
    "d'ora in poi", "d\u{2019}ora in poi", "da ora in poi", "da adesso in poi", "da oggi in poi", "da ora", "da adesso",
    "per favore", "per piacere", "from now on", "please",
];
/// The profile is for answering the person, never content of what they ask for: 2026-11-25 (collaudo-app)
/// the name from Memoria went into a game's title (next to the game's name, and as a player
/// against the CPU) and signed an e-mail nobody asked to sign.
pub const CHAT_HEAD: &str = "Cosa la persona ha chiesto di ricordare di sé (Memoria, scritto da lei). Usali in un testo o file solo se la richiesta chiede i suoi dati («la mia fattura», «una lettera da parte mia»); se non nomina nessuno, scrivi un segnaposto come «Il tuo nome»:";
/// [`CHAT_HEAD`] when Earendel is in English: the profile file keeps both (`prompt`, `prompt_en`) and
/// the chat filter reads the one of the app's language at each request.
pub const CHAT_HEAD_EN: &str = "What the person asked to remember about themselves (Memory, written by them). Put them in a text or file only when the request asks for the person's own details (\"my invoice\", \"a letter from me\"); where it names no one, write a placeholder such as \"Your name\":";
/// [`CHAT_HEAD`] for a job, in the job's language. The job's answer is in the request's language, so the
/// model's plan steps and summary are too, whatever language a line names (live 2026-11-30: «Answer me in
/// English» beside an Italian request gave an Italian answer with English steps, after paragraphs of doubt).
pub const JOB_HEAD: &str = "What the person asked Arc to remember about them (their own words). It is for working with them: never put their name or these details into the files, titles, texts or signatures you make unless the request asks for it (for example \"sign it with my name\"). Your plan steps and finish summary are in the language of the request, whatever language a line below names:";

#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    pub id: String,
    pub text: String,
    /// `chat` (an explicit message), `page` (the Memoria page) or `proposal` (a model's, confirmed later).
    pub source: String,
    pub confirmed: bool,
    pub added_at: i64,
    /// The chat whose message last said it and when the host read it ([`keep_explicit`]).
    pub said: Option<(String, i64)>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Memory {
    pub entries: Vec<Entry>,
    pub cloud: bool,
    pub next: u64,
    /// Ids of Open WebUI `memory` rows already turned into proposals ([`import_open_webui`]).
    pub imported: Vec<String>,
}

/// The folder of the profiles in this Mac's support folder, or [`ENV`] when it is set (tests).
pub fn dir() -> PathBuf {
    match std::env::var_os(ENV).filter(|v| !v.is_empty()) {
        Some(dir) => PathBuf::from(dir),
        None => crate::resident_model::io::support_dir().join(DIR),
    }
}

/// A user's key: the first 24 hex digits of the SHA-256 of their Open WebUI id, as their Projects folder.
pub fn key(user: &str) -> String {
    pycompat::text::sha256_hex(user.as_bytes())[..24].to_string()
}

fn is_key(key: &str) -> bool {
    key.len() == 24 && key.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// The profile of the user with this key (`None` for anything that is not a key).
pub fn path_for_key(dir: &Path, key: &str) -> Option<PathBuf> {
    is_key(key).then(|| dir.join(format!("{key}.json")))
}

/// The profile of an Open WebUI user, in [`dir`].
pub fn path_for_user(user: &str) -> PathBuf {
    dir().join(format!("{}.json", key(user)))
}

/// The profile of a job's owner: its workspace is `Projects/<key>/<slug>`, or `Projects/chat/<slug>`
/// for a project of Earendel's own chat (0.6), which the Mac's person owns (rc.9 read no profile and
/// kept no lesson for those: their parent is `chat`, not a key).
pub fn path_for_workspace(dir: &Path, root: &Path) -> Option<PathBuf> {
    let parent = root.parent()?;
    if parent.file_name()? == "chat" {
        return chat_project_owner(dir, root, &crate::task_loop::services::projects_dir(), &crate::task_loop::identity::local_id());
    }
    path_for_key(dir, parent.file_name()?.to_str()?)
}

/// [`path_for_workspace`] of a chat project `root` when `projects` is the projects folder and `person` the Mac's person.
pub fn chat_project_owner(dir: &Path, root: &Path, projects: &Path, person: &str) -> Option<PathBuf> {
    (root.parent()? == projects.join("chat") && !person.is_empty()).then(|| dir.join(format!("{}.json", key(person))))
}

/// A disabled chat gets an empty marker beside its owner's profile. The profile remains unchanged.
/// Hash both identifiers: the browser's chat id never becomes a path component.
pub const CHAT_SWITCH: &str = "earendel_personal_memory";

pub fn chat_switch_dir(dir: &Path, chat: &str) -> PathBuf {
    dir.join("chat-opt-outs").join(key(chat))
}

fn opt_out_path(profile: &Path, chat: &str) -> PathBuf {
    let dir = profile.parent().unwrap_or(Path::new("."));
    chat_switch_dir(dir, chat).join(profile.file_name().expect("profile has an owner"))
}

pub fn chat_enabled(profile: &Path, chat: &str) -> bool {
    if chat.is_empty() { return true; }
    matches!(std::fs::metadata(opt_out_path(profile, chat)), Err(ref error) if error.kind() == std::io::ErrorKind::NotFound)
}

pub fn set_chat_enabled(profile: &Path, chat: &str, enabled: bool) -> std::io::Result<()> {
    let path = opt_out_path(profile, chat);
    if enabled {
        match std::fs::remove_file(path) {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
            other => other,
        }
    } else {
        std::fs::create_dir_all(path.parent().expect("marker has a parent"))?;
        std::fs::write(path, [])
    }
}

fn chars(text: &str) -> usize {
    text.chars().count()
}

impl Memory {
    pub fn confirmed(&self) -> impl Iterator<Item = &Entry> {
        self.entries.iter().filter(|e| e.confirmed)
    }

    pub fn pending(&self) -> impl Iterator<Item = &Entry> {
        self.entries.iter().filter(|e| !e.confirmed)
    }

    /// Characters of the confirmed entries.
    pub fn used(&self) -> usize {
        self.confirmed().map(|e| chars(&e.text)).sum()
    }

    fn position(&self, id: &str) -> Result<usize, &'static str> {
        self.entries.iter().position(|e| e.id == id).ok_or("not_found")
    }

    /// Adds an entry; the same text again (any case) returns the entry already there.
    pub fn add(&mut self, text: &str, source: &str, confirmed: bool, now: i64) -> Result<Entry, &'static str> {
        let text = clean(text)?;
        if let Some(same) = self.entries.iter_mut().find(|e| e.text.to_lowercase() == text.to_lowercase()) {
            // Said by the person: a proposal of the same text is confirmed by it.
            if confirmed && !same.confirmed {
                same.confirmed = true;
                same.source = source.to_string();
            }
            return Ok(same.clone());
        }
        if confirmed && self.used() + chars(&text) > MAX_CHARS {
            return Err("full");
        }
        if !confirmed && self.pending().count() >= MAX_PENDING {
            return Err("too_many_pending");
        }
        self.next += 1;
        let entry = Entry { id: format!("m{}", self.next), text, source: source.to_string(), confirmed, added_at: now, said: None };
        self.entries.push(entry.clone());
        Ok(entry)
    }

    pub fn edit(&mut self, id: &str, text: &str) -> Result<Entry, &'static str> {
        let at = self.position(id)?;
        let text = clean(text)?;
        if self.entries[at].confirmed && self.used() - chars(&self.entries[at].text) + chars(&text) > MAX_CHARS {
            return Err("full");
        }
        self.entries[at].text = text;
        Ok(self.entries[at].clone())
    }

    pub fn remove(&mut self, id: &str) -> Result<(), &'static str> {
        let at = self.position(id)?;
        self.entries.remove(at);
        Ok(())
    }

    pub fn confirm(&mut self, id: &str) -> Result<Entry, &'static str> {
        let at = self.position(id)?;
        if !self.entries[at].confirmed {
            if self.used() + chars(&self.entries[at].text) > MAX_CHARS {
                return Err("full");
            }
            self.entries[at].confirmed = true;
        }
        Ok(self.entries[at].clone())
    }
}

/// One line of text, trimmed, within [`ENTRY_CHARS`].
fn clean(text: &str) -> Result<String, &'static str> {
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if text.is_empty() {
        return Err("empty");
    }
    if chars(&text) > ENTRY_CHARS {
        return Err("too_long");
    }
    Ok(text)
}

/// The profile as the chat reads it ("" when nothing is confirmed).
pub fn chat_text(memory: &Memory) -> String {
    let lines: Vec<String> = memory.confirmed().map(|e| format!("- {}", e.text)).collect();
    if lines.is_empty() {
        return String::new();
    }
    format!("{CHAT_HEAD}\n{}", lines.join("\n"))
}

/// [`chat_text`] with [`CHAT_HEAD_EN`], for the English app ("" when nothing is confirmed).
pub fn chat_text_en(memory: &Memory) -> String {
    let lines: Vec<String> = memory.confirmed().map(|e| format!("- {}", e.text)).collect();
    if lines.is_empty() {
        return String::new();
    }
    format!("{CHAT_HEAD_EN}\n{}", lines.join("\n"))
}

/// The profile next to a job's `<today>` line ("" when nothing is confirmed).
pub fn job_line(memory: &Memory) -> String {
    let lines: Vec<String> = memory.confirmed().map(|e| format!("- {}", e.text)).collect();
    if lines.is_empty() {
        return String::new();
    }
    format!("<person>{JOB_HEAD}\n{}</person>", lines.join("\n"))
}

/// Whether a model gets the profile: a model on this Mac always, any other only when allowed.
pub fn for_model(memory: &Memory, local: bool) -> bool {
    local || memory.cloud
}

/// What a message asks to keep: the words after an [`EXPLICIT`] opening, else `None`.
pub fn explicit_statement(message: &str) -> Option<String> {
    after(message, &EXPLICIT)
}

/// What a message asks to remember without naming the memory ([`PROPOSED`]), else `None`.
pub fn proposed_statement(message: &str) -> Option<String> {
    after(message, &PROPOSED)
}

fn after(message: &str, openings: &[&str]) -> Option<String> {
    let trimmed = without_lead_in(message.trim_start());
    // The openings are ASCII: compared byte for byte, ignoring case, so the cut is on a boundary.
    let opening = openings.iter().filter(|o| trimmed.get(..o.len()).is_some_and(|h| h.eq_ignore_ascii_case(o))).max_by_key(|o| o.len())?;
    let rest = trimmed[opening.len()..].trim();
    let rest = rest.trim_end_matches(['.', '!']).trim();
    (!rest.is_empty()).then(|| rest.to_string())
}

/// `text` after one of [`LEAD_INS`] and its comma, or `text` itself.
fn without_lead_in(text: &str) -> &str {
    for lead in LEAD_INS {
        // Compared byte for byte ignoring ASCII case: the cut is on a boundary.
        if !text.get(..lead.len()).is_some_and(|h| h.eq_ignore_ascii_case(lead)) {
            continue;
        }
        let rest = &text[lead.len()..];
        if rest.starts_with([' ', ',']) {
            let rest = rest.trim_start();
            return rest.strip_prefix(',').unwrap_or(rest).trim_start();
        }
    }
    text
}

pub fn to_value(memory: &Memory) -> Value {
    let entry = |e: &Entry| {
        let mut value = json!({"id": e.id, "text": e.text, "source": e.source, "confirmed": e.confirmed, "added_at": e.added_at});
        if let Some((chat, at)) = &e.said {
            value["said_in"] = json!({"chat": chat, "at": at});
        }
        value
    };
    json!({
        "version": 1,
        "cloud": memory.cloud,
        "next": memory.next,
        "entries": memory.entries.iter().map(entry).collect::<Vec<_>>(),
        "prompt": chat_text(memory),
        "prompt_en": chat_text_en(memory),
        "imported_open_webui": memory.imported,
    })
}

pub fn from_value(value: &Value) -> Result<Memory, String> {
    let entries = value.get("entries").and_then(Value::as_array).ok_or("entries missing")?;
    let imported = value.get("imported_open_webui").and_then(Value::as_array).map(|ids| ids.iter().filter_map(Value::as_str).map(str::to_string).collect()).unwrap_or_default();
    let mut memory = Memory { entries: Vec::new(), cloud: value.get("cloud").and_then(Value::as_bool).unwrap_or(false), next: value.get("next").and_then(Value::as_u64).unwrap_or(0), imported };
    for item in entries {
        let text = |k: &str| item.get(k).and_then(Value::as_str).map(str::to_string);
        let (Some(id), Some(body)) = (text("id"), text("text")) else { return Err("entry without id or text".into()) };
        memory.entries.push(Entry {
            id,
            text: body,
            source: text("source").unwrap_or_else(|| "page".into()),
            confirmed: item.get("confirmed").and_then(Value::as_bool).unwrap_or(false),
            added_at: item.get("added_at").and_then(Value::as_i64).unwrap_or(0),
            said: item.get("said_in").and_then(|s| Some((s.get("chat")?.as_str()?.to_string(), s.get("at")?.as_i64()?))),
        });
    }
    Ok(memory)
}

/// The saved profile: empty when there is no file yet; an error for a file that cannot be read, so
/// it is never overwritten by an empty one.
pub fn load(path: &Path) -> Result<Memory, String> {
    match std::fs::read_to_string(path) {
        Ok(text) => serde_json::from_str::<Value>(text.trim_start_matches('\u{feff}')).map_err(|e| e.to_string()).and_then(|v| from_value(&v)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Memory::default()),
        Err(e) => Err(e.to_string()),
    }
}

/// Written whole and moved over the old file, readable by this user only.
pub fn save(path: &Path, memory: &Memory) -> std::io::Result<()> {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let temporary = path.with_extension("json.tmp");
    let _ = std::fs::remove_file(&temporary);
    let mut file = std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&temporary)?;
    file.write_all(serde_json::to_string_pretty(&to_value(memory)).unwrap_or_else(|_| "{}".into()).as_bytes())?;
    file.sync_all()?;
    std::fs::rename(&temporary, path)
}

/// A chat message that names the memory keeps the rest as a confirmed entry, before the chat answers
/// (the filter then reads it); a plain "ricorda che …" proposes it. `Ok(None)` when the message asks
/// for neither. The entry remembers `chat` (empty when the message had none), so that chat's `ricorda`
/// tool does not propose it again.
pub fn keep_explicit(path: &Path, message: &str, now: i64, chat: Option<&str>) -> Result<Option<Entry>, String> {
    let (text, confirmed) = match (explicit_statement(message), proposed_statement(message)) {
        (Some(text), _) => (text, true),
        (None, Some(text)) => (text, false),
        (None, None) => return Ok(None),
    };
    let mut memory = load(path)?;
    let mut entry = memory.add(&text, if confirmed { "chat" } else { "proposal" }, confirmed, now).map_err(str::to_string)?;
    // The first message of a new chat comes without an id (Open WebUI assigns it afterwards): kept
    // with an empty chat, it still counts for the tool in this turn.
    if let Some(kept) = memory.entries.iter_mut().find(|e| e.id == entry.id) {
        kept.said = Some((chat.unwrap_or("").to_string(), now));
        entry = kept.clone();
    }
    save(path, &memory).map_err(|e| e.to_string())?;
    Ok(Some(entry))
}

/// What the chat's `ricorda` tool is for, as the model reads it (session_search's MCP server).
pub const TOOL_DESCRIPTION: &str = "Propone una voce per la Memoria di Earendel: cosa Arc sa di questa persona in tutte le chat. \
    Usalo quando la persona chiede di ricordare o tenere a mente qualcosa di sé per le prossime volte \
    (preferenze, strumenti, come lavora). La persona la conferma nella pagina Memoria. \
    Non serve quando il sistema dice già che è stato proposto.";

/// The chat's `ricorda` tool: `arguments.testo` proposed in the asker's profile at `path`. A model's
/// words are only proposed, as a plain "ricorda che …": the person confirms them on the Memoria page.
/// In `chat`, within [`TURN_S`] of a message the host already kept or proposed, it adds nothing: the
/// model would only say the same thing in other words (live test final27, m5 and m6).
/// `(text for the model, is_error)`.
pub fn tool_answer(path: &Path, arguments: &Value, now: i64, chat: Option<&str>) -> (String, bool) {
    let Some(text) = arguments.get("testo").and_then(Value::as_str).map(|t| t.trim().trim_end_matches(['.', '!']).trim()).filter(|t| !t.is_empty()) else {
        return (tr("Scrivi in testo che cosa ricordare.").into(), true);
    };
    let Ok(mut memory) = load(path) else {
        return (tr("Il file della memoria non si legge: non ho proposto nulla.").into(), true);
    };
    if let Some(same) = memory.confirmed().find(|e| e.text.to_lowercase() == text.to_lowercase()) {
        return (trf!("È già nella Memoria: «{}». Dillo in una frase.", same.text), false);
    }
    let this_turn = |e: &&Entry| e.said.as_ref().is_some_and(|(c, at)| (c.is_empty() || chat == Some(c.as_str())) && now - at <= TURN_S);
    if let Some(said) = memory.entries.iter().filter(this_turn).max_by_key(|e| e.said.as_ref().map(|(_, at)| *at)) {
        return if said.confirmed {
            (trf!("È già nella Memoria: «{}». Dillo in una frase.", said.text), false)
        } else {
            (trf!("È già proposto nella pagina Memoria: «{}». Non proporre altro. Rispondi in una frase: «L'ho proposto: confermalo nella pagina Memoria.»", said.text), false)
        };
    }
    let entry = match memory.add(text, "proposal", false, now) {
        Ok(entry) => entry,
        Err("too_long") => return (trf!("Troppo lungo: al massimo {} caratteri.", ENTRY_CHARS), true),
        Err("too_many_pending") => return (trf!("Ci sono già {} proposte nella pagina Memoria: la persona deve prima confermarle o eliminarle.", MAX_PENDING), true),
        Err(why) => return (trf!("Non ho proposto nulla ({}).", why), true),
    };
    if save(path, &memory).is_err() {
        return (tr("La memoria non si è potuta salvare.").into(), true);
    }
    (
        trf!("Proposto nella pagina Memoria, in attesa di conferma: «{}». Rispondi in una frase: «L'ho proposto: confermalo nella pagina Memoria.» Non dire che l'hai salvato o memorizzato.", entry.text),
        false,
    )
}

/// One Open WebUI memory, on one line, cut to [`ENTRY_CHARS`] at a word and then marked with "…".
fn shortened(text: &str) -> String {
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if chars(&text) <= ENTRY_CHARS {
        return text;
    }
    let head: String = text.chars().take(ENTRY_CHARS - 1).collect();
    let cut = head.rfind(' ').filter(|&at| at > 0).map_or(head.as_str(), |at| &head[..at]);
    format!("{}…", cut.trim_end())
}

/// Open WebUI's own memories, `(user id, row id, content)` from its `memory` table, become proposals
/// of each user's profile in `dir`, once: the row's id is kept in the profile (`imported_open_webui`),
/// so a proposal the person deletes does not come back. A user with [`MAX_PENDING`] proposals waiting
/// gets the rest at a later start; a profile that cannot be read is left alone. Open WebUI's rows are
/// not touched. Returns how many proposals were added.
pub fn import_open_webui(dir: &Path, rows: &[(String, String, String)], now: i64) -> usize {
    let mut users: Vec<&str> = Vec::new();
    for (user, _, _) in rows {
        if !users.contains(&user.as_str()) {
            users.push(user);
        }
    }
    let mut added = 0;
    for user in users {
        let Some(path) = path_for_key(dir, &key(user)) else { continue };
        let Ok(mut memory) = load(&path) else {
            eprintln!("[earendel] memoria: {} non si legge, i ricordi della chat restano da importare", path.display());
            continue;
        };
        let (before, mut changed) = (memory.entries.len(), false);
        for (_, id, content) in rows.iter().filter(|(u, _, _)| u == user) {
            if memory.imported.contains(id) {
                continue;
            }
            match memory.add(&shortened(content), "proposal", false, now) {
                Ok(_) | Err("empty") => {}
                // Ten proposals waiting: the rest at a later start.
                Err(_) => break,
            }
            memory.imported.push(id.clone());
            changed = true;
        }
        if !changed {
            continue;
        }
        match save(&path, &memory) {
            Ok(()) => added += memory.entries.len() - before,
            Err(e) => eprintln!("[earendel] memoria: {} non si è potuto salvare: {e}", path.display()),
        }
    }
    added
}

/// The model's note when the message only proposed a memory: it waits for the person's confirmation
/// on the Memoria page, so the answer must not say it is remembered (live test final15: "Ho
/// ricordato" for a proposal; final22: "Ho aggiunto alla memoria" after "it is saved as a proposal").
/// The line a proposal's answer ends with (context_budget.py PENDING_MEMORY_LINE).
pub const PENDING_LINE: &str = "Ricordo in attesa di conferma nella pagina Memoria.";
/// What a claim that a proposal was kept becomes (context_budget.py PROPOSED_SENTENCE).
pub const PROPOSED_SENTENCE: &str = "L'ho proposto: confermalo nella pagina Memoria.";

/// Sentences that say a memory was kept, which a proposal is not (final22: «Ho aggiunto alla memoria»
/// above the pending line); context_budget.py SAVED_CLAIM.
fn saved_claim() -> &'static pycompat::re::Re {
    static RE: std::sync::OnceLock<pycompat::re::Re> = std::sync::OnceLock::new();
    RE.get_or_init(|| {
        pycompat::re::Re::compile(
            r"[^.!?\n]*\b(?:ho\s+(?:aggiunto|salvato|memorizzato|registrato|annotato|ricordato)|l'ho\s+(?:aggiunto|salvato|memorizzato|registrato|annotato)|(?:me\s+lo\s+|lo\s+)?ricorderò|terrò\s+a\s+mente|è\s+stato\s+(?:aggiunto|salvato|memorizzato)|i(?:'ve| have)\s+(?:added|saved|stored|noted|remembered)|i'll\s+remember|i\s+will\s+remember)\b[^.!?\n]*[.!?]?",
            pycompat::re::I,
        )
    })
}

/// `text` with every sentence claiming a memory was kept replaced, once, by [`PROPOSED_SENTENCE`]
/// (context_budget.py `without_saved_claims`).
pub fn without_saved_claims(text: &str) -> String {
    let re = saved_claim();
    if !re.is_search(text) {
        return text.to_string();
    }
    let mut first = true;
    let swapped = re.sub_fn(text, 0, |m| {
        let found = m.as_str();
        let lead = &found[..found.len() - found.trim_start().len()];
        if std::mem::take(&mut first) {
            format!("{lead}{}", earendel_i18n::tr(PROPOSED_SENTENCE))
        } else {
            String::new()
        }
    });
    let spaces = pycompat::re::Re::compile(r"[ \t]{2,}", 0);
    pycompat::text::strip(&spaces.sub(" ", &swapped, 0)).to_string()
}

/// The answer of a message that only proposed a memory: no claim that it was kept, and the pending
/// line at the end (context_budget.py outlet, 1450-1459).
pub fn pending_answer(answer: &str) -> String {
    let content = without_saved_claims(answer);
    let pending = earendel_i18n::tr(PENDING_LINE);
    if content.contains(pending) {
        return content;
    }
    if pycompat::text::strip(&content).is_empty() {
        format!("_{pending}_")
    } else {
        format!("{}\n\n_{pending}_", pycompat::text::rstrip(&content))
    }
}

pub fn proposed_note(text: &str) -> String {
    trf!(
        "<memoria>La persona ha chiesto di ricordare: «{}». Non è stato aggiunto nulla alla memoria: è solo una proposta e vale quando la persona la conferma nella pagina Memoria (barra laterale, Memoria). Dillo esattamente in una frase breve nella lingua della persona (in italiano: «L'ho proposto: confermalo nella pagina Memoria.»). Non scrivere mai che l'hai aggiunto, salvato, registrato, memorizzato o che lo ricorderai. Non chiamare lo strumento ricorda: la proposta esiste già.</memoria>",
        text
    )
}

/// `body` with [`proposed_note`] at the end of its first system message (one at the top when there
/// is none): the chat templates refuse a system message anywhere but first.
/// What the chat says when a «ricorda che …» could not be proposed: only a full list of proposals
/// is the person's to fix (live final28r H-082); other errors stay in the log.
pub fn refused_note(error: &str) -> Option<String> {
    (error == "too_many_pending").then(|| trf!(
        "<memoria>La persona ha chiesto di ricordare qualcosa, ma non è stata fatta alcuna proposta: nella pagina Memoria ci sono già {0} proposte in attesa di conferma. Dillo esattamente in una frase breve nella lingua della persona (in italiano: «Non l'ho proposto: ci sono già {0} proposte da confermare nella pagina Memoria; conferma o elimina quelle, poi ripetimelo.»). Non scrivere mai che l'hai aggiunto, salvato, memorizzato, registrato o che lo ricorderai. Non chiamare lo strumento ricorda.</memoria>",
        MAX_PENDING
    ))
}

/// Whether a message asks to remember something ([`explicit_statement`] or [`proposed_statement`]).
pub fn asks_to_remember(message: &str) -> bool {
    explicit_statement(message).or_else(|| proposed_statement(message)).is_some()
}

/// The model's note when a temporary chat's message asks to remember something: nothing was kept.
pub fn temporary_note() -> String {
    trf!("<memoria>La persona ha chiesto di ricordare qualcosa, ma questa chat è temporanea: non è stato salvato né proposto nulla nella memoria. Dillo esattamente in una frase breve nella lingua della persona (in italiano: «Questa chat è temporanea: non salvo nulla in memoria.»). Non scrivere mai che l'hai aggiunto, salvato, memorizzato, registrato o che lo ricorderai.</memoria>")
}

pub fn add_proposed_note(body: &mut Value, text: &str) {
    add_system_note(body, &proposed_note(text));
}

/// `body` with `note` at the end of its first system message (one at the top when there is none).
pub fn add_system_note(body: &mut Value, note: &str) {
    let Some(messages) = body.get_mut("messages").and_then(Value::as_array_mut) else { return };
    match messages.first_mut().filter(|m| m["role"] == "system" && m["content"].is_string()) {
        Some(system) => {
            let joined = format!("{}\n{}", system["content"].as_str().unwrap_or(""), note);
            system["content"] = json!(joined);
        }
        None => messages.insert(0, json!({"role": "system", "content": note})),
    }
}

/// [`job_line`] of the saved profile for a job's model ("" when there is none or it may not go there).
pub fn job_line_at(path: &Path, local: bool) -> String {
    match load(path) {
        Ok(memory) if for_model(&memory, local) => job_line(&memory),
        _ => String::new(),
    }
}

/// The page's view.
pub fn payload(memory: &Memory) -> Value {
    let entry = |e: &Entry| json!({"id": e.id, "text": e.text, "source": e.source, "added_at": e.added_at});
    json!({
        "entries": memory.confirmed().map(entry).collect::<Vec<_>>(),
        "pending": memory.pending().map(entry).collect::<Vec<_>>(),
        "used": memory.used(),
        "limit": MAX_CHARS,
        "entry_limit": ENTRY_CHARS,
        "cloud": memory.cloud,
    })
}

fn reason(code: i64, why: &str) -> (i64, Value) {
    (code, json!({"reason": why}))
}

fn code_for(why: &str) -> i64 {
    match why {
        "not_found" => 404,
        "full" | "too_many_pending" => 409,
        _ => 400,
    }
}

/// The route: `(status, body)`. The caller has checked who is asking.
pub fn answer(path: &Path, method: &str, route: &str, body: &[u8], now: i64) -> (i64, Value) {
    let mut memory = match load(path) {
        Ok(memory) => memory,
        Err(_) => return reason(500, "unreadable"),
    };
    let request = serde_json::from_slice::<Value>(body).unwrap_or(Value::Null);
    let text = request.get("text").and_then(Value::as_str);
    let rest = route.strip_prefix(ROUTE).unwrap_or(route);
    let changed = match (method, rest) {
        ("GET", "") => return (200, payload(&memory)),
        ("POST", "/entries") | ("POST", "/pending") => {
            let Some(text) = text else { return reason(400, "text_required") };
            memory.add(text, if rest == "/entries" { "page" } else { "proposal" }, rest == "/entries", now).map(|_| ())
        }
        ("POST", "/cloud") => {
            let Some(on) = request.get("on").and_then(Value::as_bool) else { return reason(400, "on_required") };
            memory.cloud = on;
            Ok(())
        }
        (_, rest) if rest.starts_with("/entries/") => {
            let tail = &rest["/entries/".len()..];
            match (method, tail.strip_suffix("/confirm")) {
                ("POST", Some(id)) => memory.confirm(id).map(|_| ()),
                ("POST", None) => match text {
                    Some(text) => memory.edit(tail, text).map(|_| ()),
                    None => return reason(400, "text_required"),
                },
                ("DELETE", None) => memory.remove(tail),
                _ => return (404, json!({})),
            }
        }
        _ => return (404, json!({})),
    };
    if let Err(why) = changed {
        return reason(code_for(why), why);
    }
    if save(path, &memory).is_err() {
        return reason(500, "write_failed");
    }
    (200, payload(&memory))
}

#[cfg(test)]
mod tests {

    /// Live final28r H-082: with ten proposals waiting, «Tieni a mente che …» added nothing, the error
    /// went only to the log, and the answer said «Memoria non aggiornata» then «Ho registrato…». The
    /// chat is told why nothing was proposed, in words the person can act on.
    #[test]
    fn a_full_list_of_proposals_is_said_in_the_chat() {
        let dir = std::env::temp_dir().join(format!("memoria-piena-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let file = dir.join("u.json");
        let mut full = Memory::default();
        for n in 0..MAX_PENDING {
            full.add(&format!("proposta {n}"), "proposal", false, 1).unwrap();
        }
        save(&file, &full).unwrap();
        let refused = keep_explicit(&file, "Tieni a mente che preferisco i grafici a barre", 2, Some("c1")).unwrap_err();
        let note = refused_note(&refused).expect("a note for a full list");
        assert!(note.contains(&format!("{MAX_PENDING} proposte")) && note.contains("pagina Memoria"), "{note}");
        assert!(note.contains("Non scrivere mai che l'hai aggiunto"), "{note}");
        let en = earendel_i18n::in_english(|| refused_note(&refused).unwrap());
        assert!(en.contains(&format!("{MAX_PENDING} proposals")) && en.contains("Memory page") && en.contains("Never write that you added"), "{en}");
        assert_eq!(refused_note("disk on fire"), None, "other errors stay in the log");
        let _ = std::fs::remove_dir_all(&dir);
    }

    use super::*;

    /// Acceptance 2026-11-30 (case 2): «Make me a one-page PDF invoice…» named nobody, and the «From» block
    /// carried the name from Memory. The chat's heading says when the person's details belong in the
    /// content and what goes there otherwise, in both languages.
    #[test]
    fn the_chat_heading_uses_the_person_only_when_asked_and_a_placeholder_otherwise() {
        assert!(CHAT_HEAD_EN.contains("\"my invoice\"") && CHAT_HEAD_EN.contains("\"Your name\""), "{CHAT_HEAD_EN}");
        assert!(CHAT_HEAD.contains("«la mia fattura»") && CHAT_HEAD.contains("«Il tuo nome»"), "{CHAT_HEAD}");
    }

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("earendel-memory-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir.join(format!("{}.json", key("user-1")))
    }

    #[test]
    fn each_user_has_their_own_profile_named_like_their_projects() {
        let dir = Path::new("/m");
        assert_eq!(key("user-1").len(), 24);
        assert_ne!(path_for_user("user-1"), path_for_user("user-2"));
        assert_eq!(path_for_key(dir, &key("user-1")), Some(dir.join(format!("{}.json", key("user-1")))));
        for bad in ["../x", "", "ABCDEF0123456789abcdef01", "0123456789abcdef0123456", "0123456789abcdef012345678"] {
            assert_eq!(path_for_key(dir, bad), None, "{bad}");
        }
        let workspace = Path::new("/Users/p/Projects").join(key("user-1")).join("conta-parole");
        assert_eq!(path_for_workspace(dir, &workspace), path_for_key(dir, &key("user-1")));
        assert_eq!(path_for_workspace(dir, Path::new("/tmp/job")), None);
        // Earendel's own chat keeps its projects in Projects/chat/<slug>: the Mac's person's profile.
        let projects = Path::new("/Users/p/Projects");
        assert_eq!(chat_project_owner(dir, &projects.join("chat/a-game-1a2b3c"), projects, "user-1"), path_for_key(dir, &key("user-1")));
        assert_eq!(chat_project_owner(dir, Path::new("/tmp/chat/a-game"), projects, "user-1"), None, "a «chat» folder elsewhere");
        assert_eq!(chat_project_owner(dir, &projects.join("chat/a-game"), projects, ""), None);
    }

    #[test]
    fn only_what_the_person_said_is_kept() {
        assert_eq!(explicit_statement("Salva in memoria che preferisco Python e i commenti in italiano."), Some("preferisco Python e i commenti in italiano".into()));
        assert_eq!(explicit_statement("  remember about me that I work on a MacBook with 64 GB"), Some("I work on a MacBook with 64 GB".into()));
        assert_eq!(explicit_statement("Ricordati di me che mi chiamo Beppe!"), Some("mi chiamo Beppe".into()));
        // "ricorda che" may be about this chat only: proposed, not kept.
        assert_eq!(explicit_statement("Ricorda che il file usa il punto e virgola"), None);
        assert_eq!(proposed_statement("Ricorda che il file usa il punto e virgola"), Some("il file usa il punto e virgola".into()));
        // A question about remembering, a statement in passing, an empty request: nothing.
        for message in ["ti ricordi che ti avevo detto del progetto?", "Uso Rust al lavoro, scrivimi un parser", "salva in memoria che ", "ricorda che"] {
            assert_eq!((explicit_statement(message), proposed_statement(message)), (None, None), "{message}");
        }
    }

    /// Live test final26: «D'ora in poi tieni a mente che come editor uso Zed e non VS Code.» was
    /// not seen as a request to remember (the opening came after a lead-in), so the chat kept it in
    /// Open WebUI's own memory and the Memoria page showed nothing.
    #[test]
    fn a_request_to_remember_after_a_lead_in_is_proposed() {
        assert_eq!(proposed_statement("D'ora in poi tieni a mente che come editor uso Zed e non VS Code."), Some("come editor uso Zed e non VS Code".into()));
        assert_eq!(proposed_statement("D\u{2019}ora in poi, ricorda che uso Zed"), Some("uso Zed".into()));
        assert_eq!(proposed_statement("Per favore ricordati che il venerdì non lavoro"), Some("il venerdì non lavoro".into()));
        assert_eq!(explicit_statement("Da ora in poi salva in memoria che uso Zed"), Some("uso Zed".into()));
        assert_eq!(proposed_statement("From now on, remember that I use Zed"), Some("I use Zed".into()));
        for message in ["D'ora in poi rispondi in inglese", "per favore scrivimi un parser", "d'ora in poi"] {
            assert_eq!((explicit_statement(message), proposed_statement(message)), (None, None), "{message}");
        }
    }

    /// The chat's `ricorda` tool (session_search's MCP server): what the model asks to remember is
    /// only proposed, and the answer says so.
    #[test]
    fn the_chat_s_tool_only_proposes() {
        let file = scratch("tool");
        let (text, error) = tool_answer(&file, &json!({"testo": "Usa Zed come editor, non VS Code."}), 4, None);
        assert!(!error && text.contains("«Usa Zed come editor, non VS Code»") && text.contains("L'ho proposto: confermalo nella pagina Memoria."), "{text}");
        let memory = load(&file).unwrap();
        assert_eq!(memory.entries.len(), 1);
        let entry = &memory.entries[0];
        assert_eq!((entry.text.as_str(), entry.source.as_str(), entry.confirmed, entry.added_at), ("Usa Zed come editor, non VS Code", "proposal", false, 4));
        assert_eq!(chat_text(&memory), "", "a proposal waits for the page");
        memory_confirm(&file, &entry.id);
        let (text, error) = tool_answer(&file, &json!({"testo": "usa zed come editor, non vs code"}), 5, None);
        assert!(!error && text.contains("già nella Memoria"), "{text}");
        let (text, error) = tool_answer(&file, &json!({}), 6, None);
        assert!(error && text.contains("testo"), "{text}");
        let (_, error) = tool_answer(&file, &json!({"testo": "x".repeat(ENTRY_CHARS + 1)}), 6, None);
        assert!(error);
    }

    /// Live test final27: «Tieni a mente che quando ti chiedo un esempio di codice lo voglio in Rust.»
    /// was proposed by the host (m5) and, 8 s later and in other words, by the model's `ricorda` tool
    /// (m6). In the chat whose message the host has just read, the tool proposes nothing more.
    #[test]
    fn the_tool_does_not_propose_again_what_the_message_already_proposed() {
        let file = scratch("twice");
        let said = keep_explicit(&file, "Tieni a mente che quando ti chiedo un esempio di codice lo voglio in Rust.", 100, Some("c1")).unwrap().unwrap();
        let (text, error) = tool_answer(&file, &json!({"testo": "Quando chiede un esempio di codice, vuole che sia scritto in Rust"}), 108, Some("c1"));
        assert!(!error && text.contains(&format!("«{}»", said.text)) && text.contains("L'ho proposto: confermalo nella pagina Memoria."), "{text}");
        assert_eq!(load(&file).unwrap().entries.len(), 1, "one proposal, not two");
        // Said with "salva in memoria che": already kept, nothing to propose.
        let kept = keep_explicit(&file, "Salva in memoria che uso fish come shell", 200, Some("c3")).unwrap().unwrap();
        let (text, error) = tool_answer(&file, &json!({"testo": "La sua shell è fish"}), 205, Some("c3"));
        assert!(!error && text.contains(&format!("«{}»", kept.text)) && text.contains("già nella Memoria"), "{text}");
        assert_eq!(load(&file).unwrap().entries.len(), 2);
        // Another chat, a chat the tool cannot name, or the same chat in a later turn still propose.
        assert!(!tool_answer(&file, &json!({"testo": "Usa Zed"}), 108, Some("c2")).1);
        assert!(!tool_answer(&file, &json!({"testo": "Usa Helix"}), 108, None).1);
        assert!(!tool_answer(&file, &json!({"testo": "Usa Vim"}), 100 + TURN_S + 1, Some("c1")).1);
        assert_eq!(load(&file).unwrap().entries.len(), 5);
    }

    /// Live test final27c: the first message of a new chat (⌘N) reaches the host without a chat id,
    /// which Open WebUI assigns afterwards; the tool then sees the new id. m8 had no `said_in` and
    /// the tool proposed m9. A message read without a chat still counts for the next turn's tool.
    #[test]
    fn the_first_message_of_a_new_chat_is_not_proposed_twice() {
        let file = scratch("new-chat");
        let said = keep_explicit(&file, "Tieni a mente che preferisco le spiegazioni con un esempio pratico.", 100, None).unwrap().unwrap();
        let (text, error) = tool_answer(&file, &json!({"testo": "Preferisce le spiegazioni con un esempio pratico"}), 114, Some("c-new"));
        assert!(!error && text.contains(&format!("«{}»", said.text)) && text.contains("L'ho proposto: confermalo nella pagina Memoria."), "{text}");
        assert_eq!(load(&file).unwrap().entries.len(), 1, "one proposal, not two");
        // A later turn proposes again.
        assert!(!tool_answer(&file, &json!({"testo": "Usa Vim"}), 100 + TURN_S + 1, Some("c-new")).1);
        assert_eq!(load(&file).unwrap().entries.len(), 2);
    }

    fn memory_confirm(file: &Path, id: &str) {
        let mut memory = load(file).unwrap();
        memory.confirm(id).unwrap();
        save(file, &memory).unwrap();
    }

    /// Before the fix the chat kept what the person said in Open WebUI's `memory` table, which the
    /// Memoria page never showed. Each row becomes a proposal of its user's profile, once: a row the
    /// person then deletes on the page does not come back.
    #[test]
    fn open_webui_memories_become_proposals_once() {
        let file = scratch("import");
        let dir = file.parent().unwrap().to_path_buf();
        let row = |user: &str, id: &str, text: &str| (user.to_string(), id.to_string(), text.to_string());
        let long = format!("{} fine", "parola ".repeat(60));
        let rows = vec![row("user-1", "r1", "Usa Zed come editor"), row("user-1", "r2", &long), row("user-2", "r3", "Si chiama Anna"), row("user-1", "r4", "   ")];
        assert_eq!(import_open_webui(&dir, &rows, 7), 3);
        let mut one = load(&file).unwrap();
        let texts: Vec<String> = one.entries.iter().map(|e| e.text.clone()).collect();
        assert_eq!(texts.len(), 2, "{texts:?}");
        assert_eq!(texts[0], "Usa Zed come editor");
        assert!(chars(&texts[1]) <= ENTRY_CHARS && texts[1].ends_with('…'), "a long memory is cut, visibly: {}", texts[1]);
        assert!(one.entries.iter().all(|e| !e.confirmed && e.source == "proposal" && e.added_at == 7));
        let two = load(&dir.join(format!("{}.json", key("user-2")))).unwrap();
        assert_eq!(two.entries[0].text, "Si chiama Anna");
        // The person deletes one on the page; the next start does not bring it back.
        let first = one.entries[0].id.clone();
        one.remove(&first).unwrap();
        save(&file, &one).unwrap();
        assert_eq!(import_open_webui(&dir, &rows, 8), 0);
        assert_eq!(load(&file).unwrap().entries.len(), 1);
        // A full list of proposals leaves the rest for a later start.
        let mut full = Memory::default();
        for n in 0..MAX_PENDING {
            full.add(&format!("proposta {n}"), "proposal", false, 1).unwrap();
        }
        let crowded = dir.join(format!("{}.json", key("user-3")));
        save(&crowded, &full).unwrap();
        let later = vec![row("user-3", "r9", "Lavora di notte")];
        assert_eq!(import_open_webui(&dir, &later, 9), 0);
        let first = load(&crowded).unwrap().entries[0].id.clone();
        memory_confirm(&crowded, &first);
        assert_eq!(import_open_webui(&dir, &later, 10), 1);
        // A profile that cannot be read is never overwritten.
        let broken = dir.join(format!("{}.json", key("user-4")));
        std::fs::write(&broken, "{not json").unwrap();
        assert_eq!(import_open_webui(&dir, &[row("user-4", "r5", "x")], 11), 0);
        assert_eq!(std::fs::read_to_string(&broken).unwrap(), "{not json");
    }

    #[test]
    fn an_explicit_message_is_saved_once_and_reaches_chat_and_jobs() {
        let file = scratch("explicit");
        assert_eq!(keep_explicit(&file, "Scrivimi un parser in Rust", 1, None).unwrap(), None);
        assert!(!file.exists(), "a message that asks nothing writes nothing");
        let kept = keep_explicit(&file, "Salva in memoria che lavoro con Rust e Swift", 1, None).unwrap().unwrap();
        assert_eq!((kept.text.as_str(), kept.source.as_str(), kept.confirmed), ("lavoro con Rust e Swift", "chat", true));
        keep_explicit(&file, "salva in memoria che LAVORO con Rust e Swift", 2, None).unwrap();
        let memory = load(&file).unwrap();
        assert_eq!(memory.entries.len(), 1, "the same thing said twice is one entry");
        let saved: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
        assert_eq!(saved["prompt"], json!(format!("{CHAT_HEAD}\n- lavoro con Rust e Swift")));
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(std::fs::metadata(&file).unwrap().permissions().mode() & 0o777, 0o600);
        assert!(job_line_at(&file, true).contains("- lavoro con Rust e Swift</person>"));
        let proposed = keep_explicit(&file, "ricorda che il CSV usa il punto e virgola", 3, None).unwrap().unwrap();
        assert!(!proposed.confirmed && proposed.source == "proposal");
        assert!(!job_line_at(&file, true).contains("punto e virgola"), "a proposal waits for the page");
    }

    #[test]
    fn a_proposal_is_used_only_once_the_person_confirms_it() {
        let mut memory = Memory::default();
        let proposal = memory.add("Preferisce risposte brevi", "proposal", false, 1).unwrap();
        assert_eq!((chat_text(&memory), job_line(&memory)), (String::new(), String::new()));
        memory.confirm(&proposal.id).unwrap();
        assert!(chat_text(&memory).ends_with("- Preferisce risposte brevi"));
        // Saying it confirms a proposal of the same words too.
        let other = memory.add("Usa il fuso Europe/Rome", "proposal", false, 1).unwrap();
        memory.add("usa il fuso europe/rome", "chat", true, 2).unwrap();
        assert!(memory.entries.iter().find(|e| e.id == other.id).unwrap().confirmed);
        for _ in 0..MAX_PENDING {
            let n = memory.next;
            memory.add(&format!("proposta {n}"), "proposal", false, 3).unwrap();
        }
        assert_eq!(memory.add("una di troppo", "proposal", false, 3), Err("too_many_pending"));
    }

    #[test]
    fn the_profile_is_capped() {
        let mut memory = Memory::default();
        assert_eq!(memory.add(&"x".repeat(ENTRY_CHARS + 1), "page", true, 1), Err("too_long"));
        assert_eq!(memory.add("   ", "page", true, 1), Err("empty"));
        let mut n = 0;
        while memory.used() + ENTRY_CHARS <= MAX_CHARS {
            memory.add(&format!("{n:03}{}", "y".repeat(ENTRY_CHARS - 3)), "page", true, 1).unwrap();
            n += 1;
        }
        assert_eq!(memory.add(&"z".repeat(ENTRY_CHARS), "page", true, 1), Err("full"));
        let first = memory.entries[0].id.clone();
        assert_eq!(memory.edit(&first, &"w".repeat(ENTRY_CHARS)).map(|e| e.text.len()), Ok(ENTRY_CHARS), "an edit within the cap");
        // The entries within the cap; beside them only the head and the lines' «- ».
        assert!(memory.used() <= MAX_CHARS && chars(&chat_text(&memory)) <= MAX_CHARS + chars(CHAT_HEAD) + 100);
    }

    #[test]
    fn the_profile_goes_outside_this_mac_only_when_allowed() {
        let mut memory = Memory::default();
        memory.add("lavoro in Formray", "page", true, 1).unwrap();
        assert!(for_model(&memory, true));
        assert!(!for_model(&memory, false), "off by default");
        memory.cloud = true;
        assert!(for_model(&memory, false));
        let file = scratch("cloud");
        save(&file, &Memory { cloud: false, ..memory }).unwrap();
        assert_eq!(job_line_at(&file, false), "");
        assert!(!job_line_at(&file, true).is_empty());
    }

    #[test]
    fn the_page_reads_and_edits_it() {
        let file = scratch("page");
        let (code, view) = answer(&file, "GET", ROUTE, b"", 1);
        assert_eq!((code, view["entries"].clone(), view["limit"].clone(), view["cloud"].clone()), (200, json!([]), json!(MAX_CHARS), json!(false)));
        let (code, view) = answer(&file, "POST", "/earendel/memory/entries", br#"{"text": "Mi chiamo TestUser"}"#, 5);
        assert_eq!((code, view["entries"][0]["text"].clone(), view["used"].clone()), (200, json!("Mi chiamo TestUser"), json!(18)));
        let id = view["entries"][0]["id"].as_str().unwrap().to_string();
        let (code, view) = answer(&file, "POST", &format!("/earendel/memory/entries/{id}"), br#"{"text": "Mi chiamo Beppe"}"#, 6);
        assert_eq!((code, view["entries"][0]["text"].clone()), (200, json!("Mi chiamo Beppe")));
        let (_, view) = answer(&file, "POST", "/earendel/memory/pending", br#"{"text": "Preferisce Rust"}"#, 7);
        let pending = view["pending"][0]["id"].as_str().unwrap().to_string();
        assert_eq!(view["entries"].as_array().unwrap().len(), 1);
        let (code, view) = answer(&file, "POST", &format!("/earendel/memory/entries/{pending}/confirm"), b"", 8);
        assert_eq!((code, view["entries"].as_array().unwrap().len(), view["pending"].clone()), (200, 2, json!([])));
        let (code, view) = answer(&file, "DELETE", &format!("/earendel/memory/entries/{id}"), b"", 9);
        assert_eq!((code, view["entries"].as_array().unwrap().len()), (200, 1));
        assert_eq!(answer(&file, "DELETE", &format!("/earendel/memory/entries/{id}"), b"", 9).0, 404);
        assert_eq!(answer(&file, "POST", "/earendel/memory/cloud", br#"{"on": true}"#, 9).1["cloud"], json!(true));
        assert_eq!(answer(&file, "POST", "/earendel/memory/entries", b"{}", 9).0, 400);
        assert_eq!(answer(&file, "PUT", "/earendel/memory/entries", b"{}", 9).0, 404);
    }

    #[test]
    fn a_file_that_cannot_be_read_is_never_overwritten() {
        let file = scratch("broken");
        std::fs::write(&file, "{not json").unwrap();
        assert_eq!(answer(&file, "POST", "/earendel/memory/entries", br#"{"text": "x"}"#, 1).0, 500);
        assert!(keep_explicit(&file, "ricorda che x", 1, None).is_err());
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "{not json");
        assert_eq!(job_line_at(&file, true), "");
    }

    #[test]
    fn a_proposed_memory_is_said_to_wait_for_confirmation() {
        let mut body = json!({"messages": [{"role": "system", "content": "Arc."}, {"role": "user", "content": "Ricorda che uso il punto e virgola"}]});
        add_proposed_note(&mut body, "uso il punto e virgola");
        let m = body["messages"].as_array().unwrap();
        assert_eq!(m.len(), 2, "no system message in the middle: the chat templates refuse it");
        let note = m[0]["content"].as_str().unwrap();
        assert!(note.starts_with("Arc.\n") && note.contains("«uso il punto e virgola»") && note.contains("Non è stato aggiunto nulla alla memoria") && note.contains("pagina Memoria"), "{note}");
        let en = earendel_i18n::in_english(|| proposed_note("uso il punto e virgola"));
        assert!(en.contains("«uso il punto e virgola»") && en.contains("Nothing was added to the memory") && en.contains("Memory page"), "{en}");
        let mut bare = json!({"messages": [{"role": "user", "content": "Ricorda che x"}]});
        add_proposed_note(&mut bare, "x");
        assert_eq!(bare["messages"][0]["role"], "system");
    }


    /// The name in Memoria answers the person; it is never written into what they ask for unless the
    /// request says so: the chat's profile and the job's both say it.
    #[test]
    fn the_profile_says_the_name_stays_out_of_what_the_person_asks_for() {
        let mut memory = Memory::default();
        memory.add("Mi chiamo Ada Rossi", "chat", true, 0).unwrap();
        let chat = chat_text(&memory);
        assert!(chat.contains("solo se la richiesta chiede i suoi dati") && chat.contains("se non nomina nessuno") && chat.ends_with("- Mi chiamo Ada Rossi"), "{chat}");
        let job = job_line(&memory);
        assert!(job.contains("never put their name") && job.contains("unless the request asks for it") && job.ends_with("- Mi chiamo Ada Rossi</person>"), "{job}");
    }

    /// Live 2026-11-30 (dist-alpha-f711d93c, re-check 2): the person's note «Answer me in English» beside an
    /// Italian request. The host answered in Italian (the request's language), the model wrote its plan
    /// steps and finish summary in English, so «What Arc did» mixed the two, and its reasoning spent
    /// paragraphs (two of its first three turns) weighing the note against the job's language. The job's
    /// profile says which wins.
    #[test]
    fn the_job_profile_says_the_request_language_wins_for_its_texts() {
        let mut memory = Memory::default();
        memory.add("Answer me in English.", "chat", true, 0).unwrap();
        let job = job_line(&memory);
        assert!(job.contains("plan steps and finish summary") && job.contains("language of the request"), "{job}");
    }

}

#[cfg(test)]
mod instructions_tests {
    use super::*;

    #[test]
    fn earendels_arc_md_is_read_and_written_whole_within_its_limit() {
        let dir = std::env::temp_dir().join(format!("earendel-arc-md-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("ARC.md");
        assert_eq!(instructions_answer(&file, "GET", b""), (200, json!({"text": ""})), "none yet: empty");
        assert_eq!(instructions_answer(&file, "POST", br#"{"text":"Answer in Italian.\n"}"#).0, 200);
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "Answer in Italian.\n");
        assert_eq!(instructions_answer(&file, "GET", b"").1["text"], "Answer in Italian.\n");
        let long = json!({"text": "x".repeat(INSTRUCTIONS_LIMIT + 1)}).to_string();
        assert_eq!(instructions_answer(&file, "POST", long.as_bytes()).0, 400);
        assert_eq!(instructions_answer(&file, "POST", b"[1]").0, 400);
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "Answer in Italian.\n", "a refused write leaves it");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
