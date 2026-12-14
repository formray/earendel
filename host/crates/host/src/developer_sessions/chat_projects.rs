//! The projects the new chat's jobs made (`<projects>/chat/<name>`, `chat_v1::runner`), in the same
//! list and with the same actions as the account's own folders (contract 1.18.0). Their id is
//! `chat/<name>`. One opens only when the chat's job table names that very folder and the caller is
//! the local person, whose chat it is; anything else is `project_not_found`, a malformed id
//! `invalid_project`, as for the account's own ids.

use std::path::{Path, PathBuf};

/// The id's prefix and the folder under the projects base.
pub const PREFIX: &str = "chat/";
pub const FOLDER: &str = "chat";

/// One job of the chat: its project folder and its conversation.
#[derive(Clone, Debug)]
pub struct ChatJob {
    pub dir: PathBuf,
    pub conversation: String,
}

/// The chat's jobs and whose chat it is.
#[derive(Clone, Debug)]
pub struct ChatProjects {
    pub person: String,
    pub jobs: Vec<ChatJob>,
}

/// Where `ProjectSessions` reads them; None when the chat is not open.
pub type Source = Box<dyn Fn() -> Option<ChatProjects> + Send + Sync>;

/// The host's chat, when it is open (never opened from here).
pub fn production() -> Option<ChatProjects> {
    let svc = crate::chat_v1::opened()?;
    let jobs = svc.store().read(|c| earendel_chat::store::jobs_where(c, None, false)).ok()?;
    Some(ChatProjects {
        person: crate::task_loop::identity::local_id(),
        jobs: jobs.into_iter().map(|j| ChatJob { dir: PathBuf::from(j.project_dir), conversation: j.conversation_id }).collect(),
    })
}

/// `chat/<name>` → `<name>`: lowercase letters, digits and `-`, starting with a letter or digit,
/// as `runner::project_folder` names them. None for anything else (a path, `..`, a hidden name).
pub fn name_of(id: &str) -> Option<&str> {
    let name = id.strip_prefix(PREFIX)?;
    let ok = !name.is_empty()
        && name.len() <= 64
        && name.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
        && !name.starts_with('-');
    ok.then_some(name)
}

/// Whether `id` has the chat's prefix (then `name_of` decides whether it is well formed).
pub fn is_chat_id(id: &str) -> bool {
    id.starts_with(PREFIX)
}

/// The folders directly under `chat_root` that the jobs name, each with its conversations (each
/// once, by its first job there), in the order of their first job.
pub fn folders(chat_root: &Path, jobs: &[ChatJob]) -> Vec<(String, Vec<String>)> {
    let Ok(root) = chat_root.canonicalize() else { return Vec::new() };
    let mut out: Vec<(String, Vec<String>)> = Vec::new();
    for job in jobs {
        let Ok(dir) = job.dir.canonicalize() else { continue };
        if dir.parent() != Some(root.as_path()) {
            continue;
        }
        let Some(name) = dir.file_name().and_then(|n| n.to_str()).filter(|n| name_of(&format!("{PREFIX}{n}")).is_some()) else { continue };
        match out.iter_mut().find(|(n, _)| n == name) {
            Some((_, conversations)) => {
                if !conversations.contains(&job.conversation) {
                    conversations.push(job.conversation.clone());
                }
            }
            None => out.push((name.to_string(), vec![job.conversation.clone()])),
        }
    }
    out
}

/// The name a chat job gave the project it made ([`short_name`]; the sidebar shows it, not the folder's
/// slug) and the request it was made for: `{"name": "...", "request": "..."}`, in the folder's host-only
/// `.earendel/`.
pub const NAME_FILE: &str = ".earendel/project.json";

/// The longest name read back (a person's edit or a later rule may be longer than a made one).
const NAME_READ_CHARS: usize = 64;

/// A project's name, as a folder or a repository has one (founder, 2026-12-10: a project has a defined
/// name, a chat a summary title): at most three words in title case, never a cut request.
const NAME_WORDS: usize = 3;
const SHORT_CHARS: usize = 32;
/// The request kept for the sidebar's tip, at most this many characters.
const REQUEST_CHARS: usize = 300;

/// Words that bring the thing's own name: «called Zeta», «chiamata Zeta», «named X», «di nome X».
const NAMING: &[&[&str]] = &[
    &["called"], &["named"], &["titled"], &["chiamato"], &["chiamata"], &["chiamati"], &["chiamate"], &["intitolato"],
    &["intitolata"], &["di", "nome"], &["dal", "nome"], &["col", "nome"], &["con", "il", "nome"],
];
/// A request's leading words that name no thing: asking, wanting, articles, «new», «simple».
const LEADING: &[&str] = &[
    "please", "can", "could", "would", "will", "you", "i", "we", "me", "us", "want", "need", "like", "to", "let's", "lets",
    "make", "build", "create", "write", "code", "develop", "generate", "implement", "program", "prepare", "design", "set", "up",
    "a", "an", "the", "some", "my", "new", "simple", "small", "little", "quick", "basic",
    "per", "favore", "puoi", "potresti", "voglio", "vorrei", "mi", "ci", "serve", "servirebbe", "fammi", "fai", "fate",
    "fare", "crea", "creami", "crei", "costruisci", "costruiscimi", "scrivi", "scrivimi", "sviluppa", "sviluppami", "genera",
    "realizza", "realizzami", "prepara", "preparami", "progetta", "un", "uno", "una", "un'", "il", "lo", "la", "gli", "le",
    "l'", "nuovo", "nuova", "semplice", "piccolo", "piccola",
    // Openers and conjugated asks, as real requests begin («ottimo mi realizzi un giochino…»).
    "hi", "hey", "ok", "okay", "great", "good", "nice", "cool", "thanks", "now", "so", "also", "then", "just", "and",
    "ciao", "ottimo", "perfetto", "bene", "bello", "grazie", "allora", "ora", "adesso", "poi", "anche", "dai", "e", "ancora",
    "realizzi", "realizzeresti", "creeresti", "faresti", "faccia", "fammelo", "scriveresti", "costruiresti", "sviluppi",
    "svilupperesti", "prepari", "prepareresti", "generi", "progetti",
];
/// Words that never end a name (connectors), and that end a name brought by `NAMING`.
const CONNECTORS: &[&str] = &[
    "of", "for", "with", "and", "or", "in", "on", "to", "that", "which", "who", "where", "from", "by", "at", "the", "a", "an",
    "di", "del", "della", "dello", "dei", "degli", "delle", "per", "con", "e", "o", "in", "su", "che", "da", "dal", "il",
    "la", "lo", "un", "una", "a", "al", "alla", "nel", "nella", "dove",
];
/// Lower-case connectors inside a title-case name stay lower-case («List of Parts»).
const SMALL: &[&str] = &["of", "for", "with", "and", "or", "in", "on", "to", "the", "a", "an", "di", "del", "della", "per", "con", "e", "o", "da", "il", "la"];

const QUOTES: &[char] = &['«', '»', '"', '“', '”', '\'', '‘', '’', '`'];
const END_MARKS: &[char] = &['.', ',', ';', ':', '!', '?', ')', '('];

fn bare(word: &str) -> String {
    word.trim_matches(|c| QUOTES.contains(&c) || END_MARKS.contains(&c)).to_lowercase()
}

fn title_case(words: &[String]) -> String {
    words
        .iter()
        .enumerate()
        .map(|(i, w)| {
            if i > 0 && SMALL.contains(&w.to_lowercase().as_str()) {
                return w.to_lowercase();
            }
            let mut chars = w.chars();
            match chars.next() {
                Some(c) => c.to_uppercase().chain(chars).collect(),
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// At most [`SHORT_CHARS`]: whole words, a single long word cut inside.
fn fit_short(words: Vec<String>) -> Option<String> {
    let mut kept: Vec<String> = Vec::new();
    for w in words {
        let len: usize = kept.iter().map(|k| k.chars().count() + 1).sum::<usize>() + w.chars().count();
        if len > SHORT_CHARS {
            if kept.is_empty() {
                kept.push(w.chars().take(SHORT_CHARS).collect());
            }
            break;
        }
        kept.push(w);
    }
    let name = title_case(&kept);
    (!name.is_empty()).then_some(name)
}

/// The words after «called», «chiamata»…: up to three, ending at a mark, a closing quote or a connector.
fn named_in(words: &[&str]) -> Option<Vec<String>> {
    let lower: Vec<String> = words.iter().map(|w| bare(w)).collect();
    for i in 0..words.len() {
        for marker in NAMING {
            if i + marker.len() > words.len() || lower[i..i + marker.len()].iter().map(String::as_str).ne(marker.iter().copied()) {
                continue;
            }
            // The marker itself must not end the sentence («a page I called.»).
            if words[i + marker.len() - 1].ends_with(END_MARKS) {
                continue;
            }
            let mut out = Vec::new();
            for word in &words[i + marker.len()..] {
                let clean: String = word.trim_matches(|c| QUOTES.contains(&c) || END_MARKS.contains(&c)).to_string();
                if !out.is_empty() && CONNECTORS.contains(&clean.to_lowercase().as_str()) {
                    break;
                }
                if !clean.is_empty() {
                    out.push(clean);
                }
                let closes = word.ends_with(END_MARKS) || word.trim_end_matches(END_MARKS).ends_with(QUOTES);
                if closes || out.len() == NAME_WORDS {
                    break;
                }
            }
            if !out.is_empty() {
                return Some(out);
            }
        }
    }
    None
}

/// A new project's name from the person's request (`start_project` takes no name, and the chat's title
/// is the request's first line): the name the request gives («called Zeta» → «Zeta»), else its first
/// words that name a thing, without the asking and the articles («Make a list of parts.» → «List of
/// Parts»), at most three, never ending on a connector, in title case. None for a request without words.
pub fn short_name(request: &str) -> Option<String> {
    let line = request.lines().map(str::trim).find(|l| !l.is_empty())?;
    let words: Vec<&str> = line.split_whitespace().collect();
    if let Some(named) = named_in(&words) {
        return fit_short(named);
    }
    let skip = words.iter().take_while(|w| LEADING.contains(&bare(w).as_str()) && !w.ends_with(END_MARKS)).count();
    // A request of asking words only («make») keeps them.
    let rest = if skip < words.len() { &words[skip..] } else { &words[..] };
    let mut out: Vec<String> = Vec::new();
    for word in rest {
        let clean: String = word.trim_matches(|c| QUOTES.contains(&c) || END_MARKS.contains(&c)).to_string();
        if !clean.is_empty() {
            out.push(clean);
        }
        if word.trim_end_matches(QUOTES).ends_with(END_MARKS) || out.len() == NAME_WORDS {
            break;
        }
    }
    while out.len() > 1 && CONNECTORS.contains(&out.last().unwrap().to_lowercase().as_str()) {
        out.pop();
    }
    fit_short(out)
}

/// `name`, or «name 2», «name 3»… when another project already shows it (case ignored).
pub fn unique_name(name: &str, taken: &[String]) -> String {
    let used = |n: &str| taken.iter().any(|t| t.to_lowercase() == n.to_lowercase());
    if !used(name) {
        return name.to_string();
    }
    (2..).map(|i| format!("{name} {i}")).find(|n| !used(n)).unwrap()
}

/// The names the projects under `chat_root` show, for [`unique_name`].
pub fn taken_names(chat_root: &Path) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(chat_root) else { return Vec::new() };
    let mut names: Vec<String> = entries.flatten().filter(|e| e.path().is_dir()).filter_map(|e| e.file_name().to_str().map(str::to_string)).collect();
    names.sort();
    // Numbered as the list numbers them, so the set of names shown is the same whatever the order.
    shown_names(chat_root, &names).into_iter().filter_map(|(shown, _)| shown).collect()
}

/// The name for a new folder under `chat_root` made for `request`: [`short_name`], made unique; None
/// for a request without words.
pub fn new_name(chat_root: &Path, request: &str) -> Option<String> {
    short_name(request).map(|n| unique_name(&n, &taken_names(chat_root)))
}

/// Writes [`NAME_FILE`] in a folder a chat job has just made: its `name` and the `request` it was
/// made for (the sidebar's tip); never over one that is there, nothing without a name.
pub fn write_name(dir: &Path, name: &str, request: &str) {
    use std::io::Write;
    use std::os::unix::fs::DirBuilderExt;
    let name = name.trim();
    if name.is_empty() {
        return;
    }
    let request = request_text(request);
    let written = std::fs::DirBuilder::new().recursive(true).mode(0o700).create(dir.join(".earendel")).and_then(|()| {
        let mut file = std::fs::OpenOptions::new().write(true).create_new(true).open(dir.join(NAME_FILE))?;
        file.write_all(serde_json::json!({ "name": name, "request": request }).to_string().as_bytes())
    });
    if let Err(e) = written {
        eprintln!("[earendel-host] chat: the project's name in {}: {e}", dir.display());
    }
}

/// The request as the tip shows it: one line, whitespace collapsed, at most [`REQUEST_CHARS`].
fn request_text(request: &str) -> String {
    let clean: String = request.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    let line = clean.split_whitespace().collect::<Vec<_>>().join(" ");
    if line.chars().count() <= REQUEST_CHARS {
        return line;
    }
    let cut: String = line.chars().take(REQUEST_CHARS - 1).collect();
    format!("{}…", cut.trim_end())
}

fn name_file(dir: &Path) -> Option<serde_json::Value> {
    let bytes = earendel_sandbox::fsops::Root::from_resolved(dir.to_path_buf()).bytes(NAME_FILE, true, 4096).ok()?;
    serde_json::from_slice(&bytes).ok()
}

fn one_line(text: Option<&str>, max: usize) -> Option<String> {
    let text = text?.trim();
    (!text.is_empty() && text.chars().count() <= max && !text.chars().any(char::is_control)).then(|| text.to_string())
}

/// The name `dir`'s project shows, from [`NAME_FILE`] when it is one line of at most 64 characters (a
/// job at the open level can write there, so anything else is not shown); None without one. A name
/// written before projects had defined names (a cut request, with no `request` beside it) shows its
/// [`short_name`].
pub fn read_name(dir: &Path) -> Option<String> {
    let value = name_file(dir)?;
    let name = one_line(value["name"].as_str(), NAME_READ_CHARS)?;
    if value.get("request").is_some() {
        return Some(name);
    }
    Some(short_name(&name).unwrap_or(name))
}

/// The request `dir`'s project was made for, for the sidebar's tip: the stored `request`, else (a name
/// from before defined names) the old name, which was the request's first words.
pub fn read_request(dir: &Path) -> Option<String> {
    let value = name_file(dir)?;
    match value.get("request") {
        Some(r) => one_line(r.as_str(), REQUEST_CHARS),
        None => one_line(value["name"].as_str(), NAME_READ_CHARS),
    }
}

/// The names the listed projects under `root` show, made unique in the list's order (two projects named
/// before defined names may show the same short name), each with its request.
pub fn shown_names(root: &Path, names: &[String]) -> Vec<(Option<String>, Option<String>)> {
    let mut taken: Vec<String> = Vec::new();
    names
        .iter()
        .map(|n| {
            let dir = root.join(n);
            let shown = read_name(&dir).map(|s| unique_name(&s, &taken));
            if let Some(s) = &shown {
                taken.push(s.clone());
            }
            (shown, read_request(&dir))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A project has a defined name (founder, 2026-12-10): the one the request gives, else its first
    /// words that name a thing; one to three words, title case, never a cut request.
    #[test]
    fn a_new_project_gets_a_short_defined_name() {
        let cases = [
            ("Make a hello page called Zeta.", "Zeta"),
            ("Make a hello page called Gamma", "Gamma"),
            ("Crea una pagina chiamata «Orto Felice» con il meteo", "Orto Felice"),
            ("build a CLI named csvsum that sums columns", "Csvsum"),
            ("Fammi un gioco di nome Tris per due giocatori", "Tris"),
            ("Make a list of parts.", "List of Parts"),
            ("Build a snake game", "Snake Game"),
            ("write a python program that reads every csv file in a folder and sums the columns", "Python Program"),
            ("Fammi una pagina web per il meteo", "Pagina Web"),
            ("scrivi   un programma\nche però conta le città", "Programma"),
            ("Can you make me a simple todo app with React?", "Todo App"),
            ("a page I called.", "Page I Called"),
            ("make", "Make"),
            ("ottimo mi realizzi un giochino veloce con three.js? scegli tu cosa", "Giochino Veloce"),
            ("ok now build a weather dashboard", "Weather Dashboard"),
        ];
        for (request, name) in cases {
            assert_eq!(short_name(request).as_deref(), Some(name), "{request:?}");
        }
        assert!(short_name(&"à".repeat(60)).unwrap().chars().count() <= 32, "one long word is cut inside");
        for empty in ["", "   ", "\n\t"] {
            assert_eq!(short_name(empty), None, "{empty:?}");
        }
    }

    #[test]
    fn a_name_already_shown_gets_a_number() {
        let taken = vec!["Zeta".to_string(), "zeta 2".to_string(), "Snake Game".to_string()];
        assert_eq!(unique_name("Zeta", &taken), "Zeta 3");
        assert_eq!(unique_name("Snake Game", &taken), "Snake Game 2");
        assert_eq!(unique_name("Todo App", &taken), "Todo App");
    }

    #[test]
    fn the_name_and_its_request_are_written_once_and_read_only_when_one_line() {
        let dir = std::env::temp_dir().join(format!("earendel-project-name-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        write_name(&dir, "   ", "anything");
        assert_eq!(read_name(&dir), None, "no name: nothing written");
        write_name(&dir, "Gioco di Carte", "fammi un  gioco di carte\nper due");
        write_name(&dir, "Other", "another request");
        assert_eq!(read_name(&dir).as_deref(), Some("Gioco di Carte"), "never written over");
        assert_eq!(read_request(&dir).as_deref(), Some("fammi un gioco di carte per due"), "the request, on one line");
        // A name written before defined names (a cut request, no request beside it) shows its short name;
        // its tip is the old name.
        std::fs::write(dir.join(NAME_FILE), r#"{"name": "Make a hello page called Zeta"}"#).unwrap();
        assert_eq!(read_name(&dir).as_deref(), Some("Zeta"));
        assert_eq!(read_request(&dir).as_deref(), Some("Make a hello page called Zeta"));
        std::fs::write(dir.join(NAME_FILE), r#"{"name": "a\u0007b"}"#).unwrap();
        assert_eq!(read_name(&dir), None);
        std::fs::write(dir.join(NAME_FILE), "not json").unwrap();
        assert_eq!(read_name(&dir), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn two_old_projects_with_one_short_name_are_told_apart_in_the_list() {
        let root = std::env::temp_dir().join(format!("earendel-project-shown-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        for (folder, old) in [("a-1", "Make a hello page"), ("b-2", "Make a hello page with a footer"), ("c-3", "Build a snake game")] {
            std::fs::create_dir_all(root.join(folder).join(".earendel")).unwrap();
            std::fs::write(root.join(folder).join(NAME_FILE), serde_json::json!({ "name": old }).to_string()).unwrap();
        }
        let names: Vec<String> = ["a-1", "b-2", "c-3"].iter().map(|n| n.to_string()).collect();
        let shown: Vec<Option<String>> = shown_names(&root, &names).into_iter().map(|(s, _)| s).collect();
        assert_eq!(shown, [Some("Hello Page".to_string()), Some("Hello Page 2".to_string()), Some("Snake Game".to_string())]);
        assert_eq!(new_name(&root, "make me a hello page").as_deref(), Some("Hello Page 3"), "a new one is told apart too");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn only_a_plain_folder_name_is_an_id() {
        assert_eq!(name_of("chat/hello-4ac1e5"), Some("hello-4ac1e5"));
        for bad in ["chat/", "chat/..", "chat/a/b", "chat/.x", "chat/Hello", "chat/-x", "hello", "chat/a b"] {
            assert_eq!(name_of(bad), None, "{bad}");
        }
    }
}
