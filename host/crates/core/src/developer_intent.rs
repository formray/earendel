//! Port of `scripts/developer_intent.py`: pure selection of an explicitly requested local
//! developer workflow. The caller resolves body.messages to the active branch before selection.
//! Assistant prose, caller metadata and saved sibling branches confer no permissions.
//!
//! The route memo (`_ROUTES` in Python) is explicit state: [`Routes`].

use crate::developer_contract::{Contract, Field};
use earendel_i18n::{tr, trf};
use crate::py::{self, get, list, truthy};
use pycompat::pyre;
use pycompat::re::{escape, Re, I, S};
use pycompat::text::{sha256_hex, squash_ws, strip_chars};
use serde_json::{json, Map, Value};

pub const DEVELOPER_ID: &str = "developer.project";
pub const DEVELOPER_VERSION: &str = "1.0.0";
// A job's own time is not a cap on a slow model (founder, 2026-11-29: if a job needs an hour, it takes an
// hour). It ends at finish, at the person's Stop or at its turn count; an hour (1.5 for a model under 15
// tokens/s) stopped Qwen3.8 27B at 10-12 tokens/s. A week stays only so the arithmetic of a deadline holds.
pub const DEVELOPER_LIMIT_S: u64 = 7 * 24 * 3600;
pub const DEVELOPER_INPUT_HELP: &str = "Descrivi il progetto da creare o modificare. Se vuoi usare un linguaggio specifico, indicane il nome. \
Se dai un nome al progetto, usa lettere ASCII, cifre, trattini o underscore. Earendel sceglie la cartella di lavoro locale.";

/// The card's sentence when a request places the project in one of the person's folders.
pub const PERSON_FOLDER_HELP: &str = "Arc crea i progetti nella propria cartella, non in una tua. Se la cartella è quella da leggere o su cui provare il programma, dillo (per esempio «che legga i file in …»); altrimenti toglila e riprova.";

pub const CLARIFIED_LABEL: &str = "\n\nRisposte dell’utente alle domande:\n";
pub const FOLLOW_LABEL: &str = "\n\nRichiesta successiva dell’utente:\n";
/// [`CLARIFIED_LABEL`] and [`FOLLOW_LABEL`] in the English app: the job's model reads the labels in
/// Earendel's language; a request joined in either language is read back (a chat keeps both).
pub const CLARIFIED_LABEL_EN: &str = "\n\nThe person's answers to the questions:\n";
pub const FOLLOW_LABEL_EN: &str = "\n\nThe person's next request:\n";

/// The follow-up label to join requests with, in Earendel's language.
pub fn follow_label() -> &'static str {
    earendel_i18n::pick(FOLLOW_LABEL, FOLLOW_LABEL_EN)
}

/// The answers label to join a request with, in Earendel's language.
pub fn clarified_label() -> &'static str {
    earendel_i18n::pick(CLARIFIED_LABEL, CLARIFIED_LABEL_EN)
}

/// The last follow-up label in `request`, either language: (where, its length).
pub fn last_follow(request: &str) -> Option<(usize, usize)> {
    [FOLLOW_LABEL, FOLLOW_LABEL_EN].iter().filter_map(|l| request.rfind(l).map(|at| (at, l.len()))).max_by_key(|(at, _)| *at)
}

/// Keep the latest action distinct from the project history in model-facing prompts.
pub fn model_request_section(request: &str) -> String {
    match last_follow(request) {
        Some((offset, length)) => format!(
            "<project_history note=\"Earlier requests on this branch, for context when the current request refers to prior work.\">\n{}\n</project_history>\n<request>\n{}\n</request>",
            &request[..offset], &request[offset + length..]
        ),
        None => format!("<request>\n{request}\n</request>"),
    }
}

/// `request` before its first follow-up label (either language), or all of it.
pub fn before_follow(request: &str) -> &str {
    let first = [FOLLOW_LABEL, FOLLOW_LABEL_EN].iter().filter_map(|l| request.find(l)).min();
    first.map_or(request, |at| &request[..at])
}

/// `request` after its last follow-up label (either language), or all of it.
pub fn after_follow(request: &str) -> &str {
    last_follow(request).map_or(request, |(at, len)| &request[at + len..])
}

fn dev_action() -> &'static Re {
    pyre!(concat!(r"\b(?:costruisc\w*|costruire|realizz\w*|implement\w*|svilupp\w*|",
                  r"crea\w*|genera\w*|modific\w*|aggiorn\w*|corregg\w*|ripara\w*|",
                  r"compil\w*|migr\w*|verifica|verify|check|build|create|make|develop|modify|update|fix)\b"), I)
}

fn target() -> &'static Re {
    pyre!(concat!(r"\b(?:app(?:licazione)?|progett\w*|frontend|front[ -]end|backend|back[ -]end|",
                  r"api|gioco|game|sito|website|interfaccia|programma|program|software|",
                  r"eseguibile|executable|build|project|server|servizio|service|sorgenti|sources|sqlite|database)\b"), I)
}

fn exclude() -> &'static Re {
    pyre!(concat!(r"\b(?:non\s+(?:\w+\s+){0,3}(?:costru\w*|crea\w*|implement\w*|",
                  r"svilupp\w*|modific\w*|compil\w*|genera\w*|verific\w*|verify|check|esegu\w*|avvia\w*|mett\w*|salva\w*|esporta\w*|continu\w*|proced\w*)|",
                  r"senza\s+(?:creare|costruire|implementare|compilare)|do not|don't|",
                  r"without\s+(?:creating|building)|come\s+(?:(?:si|posso|faccio\s+a)\s+)?",
                  r"(?:costru\w*|crea\w*|implement\w*|svilupp\w*|compil\w*|verific\w*|verify|check)|",
                  r"how\s+(?:to|do|can)|spiega\w*|explain|tutorial|esempio|example|",
                  r"ipotetic\w*|hypothetical|potresti\s+solo\s+descrivere)\b"), I)
}

fn cancel() -> &'static Re {
    pyre!(concat!(r"(?:^|[.;!?,])\s*(?:(?:ma|but)\s+)?",
                  r"(?:annulla(?:\s+(?:(?:la|il|questa|questo)\s+)?",
                  r"(?:richiesta|lavoro|progetto|task|operazione|tutto))?|",
                  r"cancel(?:\s+(?:(?:the|this)\s+)?(?:request|task|work|job|project|operation|everything|it))?|",
                  r"ferma\s+(?:il\s+)?(?:lavoro|progetto|task)|",
                  r"stop(?:\s+(?:(?:the|this)\s+)?(?:work|task|job|operation|everything|it))?)",
                  r"(?=\s*(?:[.;!?]|$))"), I)
}

fn source_preservation() -> &'static Re {
    pyre!(concat!(r"\b(?:non\s+modificare|do\s+not\s+modify|don't\s+modify)\s+",
                  r"(?:(?:il\s+file|the\s+file|file)\s+)?",
                  r"(?P<path>(?:[A-Za-z0-9_-]+/)*[A-Za-z0-9_][A-Za-z0-9_.-]*",
                  r"\.(?:rs|py|js|mjs|cjs|ts|tsx|jsx|html|css|json))",
                  r"(?=\s*(?:[.;!?]|$)|\s+(?:e|and)\s+(?:non\s+\w*(?:are|ere|ire)\b|",
                  r"do\s+not\b|don't\b|(?:mantieni|conserva|preserva|keep|preserve|retain)\b))"), I)
}

fn follow() -> &'static Re {
    pyre!(concat!(r"^(?:(?:ok|s[iì]|yes|bene|va bene)[,!. ]*)?",
                  r"(?:vai|procedi|fallo|continua|go ahead|do it|continue)\b|",
                  r"^(?:e\s+poi\s+)?(?:metti|salva|compila|avvia|esegui|lancia|",
                  r"modific\w*|aggiorn\w*|corregg\w*|ripara\w*|aggiung\w*)\b"), I)
}

fn build() -> &'static Re {
    pyre!(r"\b(?:compil\w*|build|eseguibile|executable|binario|binary)\b", I)
}

fn launch() -> &'static Re {
    pyre!(r"\b(?:avvia\w*|esegui\w*|lancia\w*|launch|run|start|giocabile|playable)\b", I)
}

// A Rust program the user wants to see is a native window app, even when the
// request never says "avvia/esegui". Command-line or library requests stay CLI.
fn rust_visible() -> &'static Re {
    pyre!(concat!(r"\b(?:finestr\w*|window\w*|desktop|scrivania|schermo|screen|mostr\w*|",
                  r"visualizz\w*|contatore|counter|grafic\w*|gui|display|show\w*|disegn\w*|draw\w*|",
                  r"tempo reale|real[- ]time)\b"), I)
}

fn rust_cli() -> &'static Re {
    pyre!(r"\b(?:riga di comando|command[- ]line|cli|terminale|terminal|librer\w*|library|crate)\b", I)
}

fn desktop() -> &'static Re {
    pyre!(concat!(r"\b(?:mett\w*|salva\w*|esporta\w*|copia\w*|put|save|export|copy)\b",
                  r".{0,120}\b(?:desktop|scrivania)\b|",
                  r"\b(?:eseguibile|binario|executable)\b.{0,30}\b(?:sul|su|on|to)\s+(?:the\s+)?(?:desktop|scrivania)\b"), I)
}

/// The id of a project Arc made (`progetto-` and 12 hex digits), as Progetti locali copies it.
fn project_id() -> &'static Re {
    pyre!(r"(?<![\w-])progetto-[0-9a-f]{12}(?![\w-])")
}

/// The Arc project ids a message names, in order.
pub fn named_project_ids(text: &str) -> Vec<String> {
    project_id().findall(text).iter().map(|n| n.one().to_string()).collect()
}

fn slug() -> &'static Re {
    pyre!(r"[A-Za-z0-9][A-Za-z0-9_-]{0,63}\Z")
}

// `_HOST_PATH` and `_PLACED_AT + _HOST_PATH` of the Python module, spelled out in each pattern.
fn host_path() -> &'static Re {
    pyre!(r"(?:(?<!\w)/(?:Users|tmp|private|home|var|etc)(?:/|\b)|\b[A-Za-z]:[\\/])")
}

/// `_text`: message content as text (a list of parts keeps the `text` parts).
pub fn text(value: &Value) -> String {
    match value {
        Value::String(s) => s.clone(),
        Value::Array(parts) => parts
            .iter()
            .filter_map(|p| p.as_object().and_then(|o| o.get("text")).and_then(Value::as_str))
            .collect::<Vec<_>>()
            .join("\n"),
        _ => String::new(),
    }
}

/// Remove presentation and quoted data only for intent classification.
pub fn normalize_developer_intent(value: &Value) -> String {
    let text = text(value).replace("\r\n", "\n").replace('\r', "\n");
    let text = pyre!(r"```.*?(?:```|\Z)|~~~.*?(?:~~~|\Z)|`[^`]*`", S).sub(" ", &text, 0);
    let text = pyre!(r"(?m)^\s*>.*$").sub(" ", &text, 0);
    let text = pyre!(r#""[^"\n]*"|“[^”\n]*”|«[^»\n]*»|(?<!\w)\x27[^\x27\n]*\x27(?!\w)"#).sub(" ", &text, 0);
    let text = pyre!(r"(?m)^\s*(?:[-*+]\s+|\d+[.)]\s+)+").sub("", &text, 0);
    strip_chars(&squash_ws(&text), " *").to_string()
}

/// `_current`: the current user message of a body.
pub fn current(body: &Value) -> String {
    let direct = get(body, "user_message");
    if !direct.is_null() {
        return if direct.is_object() { text(get(direct, "content")) } else { text(direct) };
    }
    list(get(body, "messages"))
        .iter()
        .rev()
        .find(|m| m.is_object() && get(m, "role").as_str() == Some("user"))
        .map(|m| text(get(m, "content")))
        .unwrap_or_default()
}

/// `_branch_users`: earlier user messages of the active branch, oldest first.
pub fn branch_users(body: &Value, current: &str) -> Vec<String> {
    let mut messages: Vec<&Value> = list(get(body, "messages")).iter().filter(|m| m.is_object()).collect();
    let direct = get(body, "user_message");
    // If graph identities remain, only explicit ancestors may be consulted.
    if direct.as_object().map(|d| d.contains_key("parentId")).unwrap_or(false)
        && messages.iter().any(|m| truthy(get(m, "id")))
    {
        let mut by_id: Map<String, Value> = Map::new();
        for m in &messages {
            if let Some(id) = get(m, "id").as_str() {
                by_id.insert(id.to_string(), (*m).clone());
            }
        }
        let mut chain: Vec<Value> = Vec::new();
        let mut visited: Vec<String> = Vec::new();
        let mut parent = get(direct, "parentId").clone();
        while let Some(p) = parent.as_str().map(str::to_string) {
            if visited.contains(&p) || !by_id.contains_key(&p) {
                break;
            }
            visited.push(p.clone());
            let item = by_id[&p].clone();
            parent = get(&item, "parentId").clone();
            chain.push(item);
        }
        chain.reverse();
        let users: Vec<String> =
            chain.iter().filter(|m| get(m, "role").as_str() == Some("user")).map(|m| text(get(m, "content"))).collect();
        return pop_current(users, current);
    }
    messages.retain(|m| get(m, "role").as_str() == Some("user"));
    pop_current(messages.iter().map(|m| text(get(m, "content"))).collect(), current)
}

fn pop_current(mut users: Vec<String>, current: &str) -> Vec<String> {
    if users.last().map(|u| u == current).unwrap_or(false) {
        users.pop();
    }
    users
}

pub fn source_only(intent: &str) -> bool {
    let head = pyre!(r"\b(?:con\s+(?:questo|il|seguente)\s+contenuto|contenente|with\s+(?:this\s+)?content)\b", I)
        .split_str(intent, 1)
        .swap_remove(0);
    // A filename such as backend.py or progetto.rs is not a project request.
    let target_head = pyre!(r"\b(?:chiamato|named)\s+\S+", I).sub(" ", &head, 0);
    let target_head = pyre!(r"\b[A-Za-z0-9_.-]+\.(?:rs|py|js|ts|html|css|json|txt|md)\b", I).sub(" ", &target_head, 0);
    pyre!(r"(?:crea\w*|costruisc\w*|costruire|metti\w*|mettere|genera\w*|salva\w*|create|save)\s+(?:un\s+|a\s+)?file\b", I)
        .is_match(&head)
        && !target().is_search(&target_head)
}

pub fn excluded(intent: &str) -> bool {
    exclude().is_search(intent)
        || cancel().is_search(intent)
        || pyre!(r"^(?:parliamo|discutiamo|considera|valuta|discuss|consider)\b", I).is_match(intent)
        || pyre!(r"^(?:non\s+|do\s+not\s+|don't\s+)migr\w*\b", I).is_match(intent)
        || pyre!(r"\bcome\s+(?:(?:si|posso|faccio\s+a)\s+)?migr\w*\b", I).is_search(intent)
}

/// Current explicit SQLite action only; selected data is not authorization.
pub fn migration_requested(value: &Value) -> bool {
    let intent = selection_intent(value);
    // Project names and filenames are data, not durable-action verbs. A bare
    // infinitive inside discussion does not authorize changing copied data.
    let intent = pyre!(r"\b(?:progetto|project)\s+(?:chiamato|denominato|named)\s+\S+", I).sub(" ", &intent, 0);
    let intent = pyre!(r"\b[\w.-]+\.(?:sql|sqlite|sqlite3|db)\b", I).sub(" ", &intent, 0);
    if pyre!(r"^(?:parliamo|discutiamo|considera|valuta|discuss|consider)\b", I).is_match(&intent) {
        return false;
    }
    let action = pyre!(concat!(r"(?:^|[.;!?]|\b(?:e|poi|and|then))\s*",
                               r"(?:(?:ok|s[iì]|puoi|per favore|please)\s+)*",
                               r"(?:migra(?:la|lo)?|migrate)(?![\w-])|",
                               r"^(?:(?:voglio|vorrei|puoi)\s+migrare|(?:want to|I want to|can you|could you)\s+migrate)(?![\w-])"), I)
        .is_search(&intent);
    action
        && !excluded(&intent)
        && pyre!(r"\bsqlite\b", I).is_search(&intent)
        && !pyre!(r"\b(?:non\s+(?:\w+\s+){0,3}|do\s+not\s+|don't\s+|senza\s+)migr\w*\b", I).is_search(&intent)
}

/// An explicit current check with global byte preservation, not a repair.
///
/// This only removes write permission. Quoted instructions, partial-file
/// constraints and conflicting requests cannot select the narrower workflow.
/// SQL must already exist when the current action requests a migration.
pub fn source_verification_requested(value: &Value) -> bool {
    let intent = normalize_developer_intent(value);
    if intent.is_empty()
        || cancel().is_search(&intent)
        || pyre!(r"\b(?:spiega\w*|explain|tutorial|esempio|example|ipotetic\w*|hypothetical)\b", I).is_search(&intent)
        || pyre!(r"^(?:parliamo|discutiamo|considera|valuta|discuss|consider|how\b|come\b)", I).is_match(&intent)
        || pyre!(r"\b(?:non\s+|do\s+not\s+|don't\s+)(?:verific\w*|check|verify|migr\w*|conserv\w*|preserv\w*|keep|retain|mantien\w*)\b", I).is_search(&intent)
        || pyre!(r"\b(?:aggiung\w*|add|adding|crea\w*|create|genera\w*|generate|implement\w*|ripara\w*|repair|corregg\w*|fix|riscrivi|rewrite|svilupp\w*|develop)\b", I).is_search(&intent)
        || pyre!(r"\b(?:tranne|eccetto|except|excluding)\b", I).is_search(&intent)
        || pyre!(r"\b(?:nuov\w*|new|additional)\s+(?:source\s+)?(?:file|test\w*|feature\w*|funzion\w*|endpoint\w*)\b", I).is_search(&intent)
        || pyre!(r"\b(?:modific\w*|modify|edit|change|aggiorn\w*|update)\s+(?:(?:il|i|gli|the|existing)\s+)*(?:sorgenti|sources|source|file|files|codice|code)\b", I).is_search(&intent)
    {
        return false;
    }
    let mut preserved = false;
    for clause in pyre!(r"[.!?;]").split_str(&intent, 0) {
        if pyre!(r"\b(?:solo|only|tranne|eccetto|except|excluding)\b", I).is_search(&clause) {
            continue;
        }
        if pyre!(r"\b(?:conserva|mantieni|preserva|keep|preserve|retain)\b", I).is_search(&clause)
            && pyre!(r"\b(?:tutti\s+(?:\w+\s+){0,4}sorgenti|all\s+(?:(?:the|existing|current|original|project)\s+)*(?:sources|source\s+files|files))\b", I).is_search(&clause)
            && pyre!(r"\b(?:byte[ -]per[ -]byte|byte[ -]for[ -]byte|invariat\w*|unchanged|intatt\w*)\b", I).is_search(&clause)
        {
            preserved = true;
            break;
        }
    }
    if !preserved {
        return false;
    }
    if migration_requested(value) {
        return pyre!(concat!(r"\b(?:sql|[\w.-]+\.sql)\b.{0,35}\b(?:esistente|esistenti|existing)\b|",
                             r"\bexisting\s+(?:sql|[\w.-]+\.sql|migration\s+(?:sql|script))\b"), I)
            .is_search(&intent);
    }
    pyre!(r"(?:^|[.;!?]|\b(?:e|poi|and|then))\s*(?:please\s+)?(?:verifica|verify|check)\b", I).is_search(&intent)
}

/// A request that only asks to run or check the project and report: run or check verbs with
/// something a project runs (its tests, its build, the program), and no verb that asks to change,
/// create or fix anything. Live final27, 2026-11-02: «Esegui i test del progetto e dimmi in una riga
/// se passano» ran the tests, then edited main.py for 10 minutes. Generic: no words of any test request.
pub fn run_only_requested(text: &str) -> bool {
    run_only_in(text, false)
}

/// [`run_only_requested`] for the last message of a chat; `continues`: it follows a project request
/// of the same chat, so that project is what runs («compilalo», «avvia il server», «puoi verificare
/// che compili ancora?» name no runnable word but mean it: routing corpus, 2026-11-26).
/// The person who forbids any change («don't change anything, just tell me…») and a plain question
/// that asks for no change («what does the parse function do?») ask for nothing to be written either.
pub fn run_only_in(text: &str, continues: bool) -> bool {
    let intent = normalize_developer_intent(&py::s(text));
    if intent.is_empty() || cancel().is_search(&intent) {
        return false;
    }
    if asks_changes(&intent) {
        return false;
    }
    if forbids_changes(&intent) {
        return true;
    }
    // A question about the project («what does the parse function do?», «cosa fa la funzione…?»). Only
    // one that opens with a question word: «puoi renderlo più veloce?» asks for a change in a verb no
    // list holds, and a complaint («why doesn't it start?», «perché non parte?») wants it fixed.
    if continues
        && intent.ends_with('?')
        && pyre!(r"^(?:(?:e|ma|and|but|ok)\s+)?(?:what|which|where|who|cosa|cos|che\s+cosa|quale|quali|dove|chi)\b", I).is_search(&intent)
        // «what about a pause button?», «what if…»: a proposal, a change.
        && !pyre!(r"\b(?:what|how)\s+(?:about|if)\b", I).is_search(&intent)
        && !pyre!(r"\b(?:non|not|no|never|mai)\b|n\W?t\b", I).is_search(&intent)
    {
        return true;
    }
    // «it doesn't start», «il progetto non compila»: a complaint, which wants it fixed.
    if pyre!(concat!(r"\b(?:non|not|never|mai|doesn\W?t|don\W?t|won\W?t|can\W?t|cannot|isn\W?t|didn\W?t)\s+(?:\w+\s+)?",
                     r"(?:si\s+)?(?:esegu\w*|lanci\w*|avvi\w*|run\w*|execut\w*|launch\w*|start\w*|compil\w*|build\w*|parte|partire|work\w*|funzion\w*)\b"), I)
        .is_search(&intent)
    {
        return false;
    }
    let runnable = pyre!(r"\b(?:test|tests|build|compila|compile|compiles|progetto|project|programma|program|app|suite|script|pytest|cargo|npm|make)\b", I);
    let existing = without_new_things(&intent);
    if runnable.is_search(&intent) {
        // The run is the request itself only when its verb heads a sentence, after a courtesy at most
        // (collaudo-livelli l3, 2026-11-27: «Make up a CSV of … check-ins …, then with pandas …» was
        // run-only on «check» inside a noun and «Make»). A run verb in a later clause of a sentence that
        // opens on another verb is a step of a request to make something, whatever that verb is.
        let heads = pyre!(concat!(
            r"(?:^|[.;!?:]\s+)(?:(?:ok|okay|please|per\s+favore|now|ora|adesso|just|solo|again|di\s+nuovo|",
            r"can\s+you|could\s+you|would\s+you|puoi|potresti|riesci\s+a)[\s,]+)*",
            r"(?:esegu\w*|lanci\w*|rilanci\w*|avvi\w*|run|rerun|execute|launch|start|controll\w*|verific\w*|check|verify|",
            r"testa|compil\w*|compile|build)(?![\w-])"), I);
        return heads.is_search(&intent) && runnable.is_search(&existing);
    }
    // With no runnable word the project is the object only when the run verb is the request itself:
    // at the start of a clause, or after «can you / puoi»… («compilalo», «start the server»). Told as a
    // fact or a wish («when I run it nothing happens», «the game should start with three lives») it
    // describes a change (routing corpus probes, 2026-11-26).
    continues
        && pyre!(concat!(
            r"(?:^|[.;!?,:]\s*|\b(?:e|ed|and|then|poi)\s+)(?:(?:ok|okay|please|per\s+favore|now|ora|adesso|just|solo|again|",
            r"di\s+nuovo|can\s+you|could\s+you|puoi|potresti|riesci\s+a)\s+)*",
            r"(?:esegu\w*|lanci\w*|rilanci\w*|avvi\w*|run|rerun|execute|launch|start|controll\w*|verific\w*|check|verify|",
            r"testa\w*|compil\w*|compile|build)\b"), I).is_search(&intent)
}

/// The request without the things it names with an indefinite article («run a script that…», «esegui
/// uno script che…», «with a Python script find…»): those are new things to make, not the project's own
/// (collaudo-livelli l3, 2026-11-27).
fn without_new_things(intent: &str) -> String {
    // Only things a request authors: «run a build», «run one test», «esegui uno dei test» stay runs.
    pyre!(concat!(r"\b(?:a|an|un|uno|una|un')\s+(?:[\w'-]+\s+){0,3}?",
                  r"(?:programma|program|app|script|tool|strumento|file|modul\w*|module|class|funzion\w*|function)\b"), I)
        .sub(" ", intent, 0)
}

/// «senza cambiare nulla», «non modificare niente», «don't change anything»: no file is to change.
fn forbids_changes(intent: &str) -> bool {
    pyre!(concat!(
        r"\b(?:senza|without)\s+(?:\w+\s+)?(?:cambi\w*|modific\w*|toccar\w*|chang\w*|modify\w*|touch\w*|edit\w*)\b|",
        r"\b(?:non|don\W?t|do\s+not)\s+(?:cambi\w*|modific\w*|toccar\w*|tocc\w*|change|modify|touch|edit)\b"
    ), I).is_search(intent)
}

/// Verbs that ask to change, create or fix something, once «senza cambiare nulla» and the like are left out.
fn asks_changes(intent: &str) -> bool {
    let kept = pyre!(concat!(
        r"\b(?:senza|without)\s+(?:\w+\s+)?(?:cambi\w*|modific\w*|toccar\w*|chang\w*|modify\w*|touch\w*|edit\w*)\b|",
        r"\b(?:non|don\W?t|do\s+not)\s+(?:cambi\w*|modific\w*|toccar\w*|change|modify|touch|edit)\b"
    ), I).sub(" ", intent, 0);
    pyre!(concat!(
        // "Build" can mean author a new artifact or compile the current project.
        r"\bbuild\s+(?:me\s+)?(?:a|an|one|new|single)\s+(?:(?:new|single|self[- ]contained|standalone|static|interactive)\s+)*(?:html\s+(?:file|page)|web\s?page)\b|",
        r"\b(?:aggiung\w*|add|adding|crea\w*|create|genera\w*|generate|implement\w*|ripar\w*|repair|corregg\w*|corrett\w*|correct|",
        r"fix\w*|riscriv\w*|rewrite|scriv\w*|write|svilupp\w*|develop|modific\w*|modify|edit\w*|cambi\w*|change|aggiorn\w*|update|",
        r"sistem\w*|risolv\w*|resolve|solve|migliora\w*|improve|refactor\w*|rinomin\w*|rename|cancell\w*|elimin\w*|delete|",
        r"rimuov\w*|remove|sposta\w*|move|install\w*|convert\w*|traduc\w*|translate|fai\s+passare|make\s+(?:it|them|the)\b|",
        // Asking for a new thing in other words (collaudo-f72833bb 2026-11-26: «Make a Rust
        // command-line tool … Include tests that run with cargo test» was taken as «only run the tests»).
        r"(?:make|build)\s+(?:me\s+)?(?:a|an|one|some|two|three)\b|includ\w*|prepar\w*|produc\w*|costrui\w*|realizz\w*|",
        r"fammi\b(?!\s+\w+(?:are|ere|ire)\b)|fai\s+(?:un|una|uno)\b|",
        r"^(?:(?:un|uno|una|a|an)\s+(?:\w+\s+)?|un\W)(?:programm\w*|script|tool|strument\w*|app\w*|utility|convertitor\w*|program|game|gioc\w*)\b|mi\s+serv\w+|i\s+(?:need|want|would\s+like)\b|vorrei|voglio)"
    ), I).is_search(&kept)
}

/// A request that only asks to find, show or explain the project's code (its files, lines, functions)
/// and to change nothing. Live final27s, 2026-11-03: «Nel progetto trova in quali file e in quali righe
/// si calcola la media dei voti, e mostrami quelle righe senza cambiare nulla». Generic: no test words.
pub fn inspection_requested(text: &str) -> bool {
    let intent = normalize_developer_intent(&py::s(text));
    if intent.is_empty() || cancel().is_search(&intent) || asks_changes(&intent) {
        return false;
    }
    let looks = pyre!(concat!(
        r"\b(?:trova\w*|cerca\w*|mostra\w*|indica\w*|elenca\w*|leggi\w*|spiega\w*|dimmi|dove|quale|quali|in\s+che|",
        r"find|show|list|where|which|explain|locate|tell\s+me)\b"
    ), I);
    let code = pyre!(concat!(
        r"\b(?:progett\w*|project|codice|code|file|righ[ae]|line|lines|funzion\w*|function\w*|class[ei]?|class|modul\w*|module|",
        r"metod\w*|method\w*|variabil\w*|variable\w*|script|sorgent\w*|source)\b"
    ), I);
    // A purpose clause can describe what a program's users will be able to
    // find. Only the instruction itself can request a source inspection.
    if !looks.is_search(&intent) || !code.is_search(&without_new_things(&intent)) {
        return false;
    }
    let instruction = pyre!(concat!(
        r"\b(?:cos[iì]|affinché)\s+(?:\w+\s+){0,5}?",
        r"(?:poss(?:o|iamo|ono|ano|a)|può)\s+(?:trovare|cercare|mostrare|elencare)\b|",
        r"\bso(?:\s+that)?\s+(?:\w+\s+){1,5}?(?:can|could)\s+(?:find|show|list|locate)\b"
    ), I).sub(" ", &intent, 0);
    looks.is_search(&instruction)
}

/// The message the person wrote last: a follow-up's own text; never answers to a project's questions.
fn last_request(request: &str) -> Option<&str> {
    if request.contains(CLARIFIED_LABEL) || request.contains(CLARIFIED_LABEL_EN) {
        return None;
    }
    Some(after_follow(request))
}

/// Keep narrow secondary source-preservation constraints out of selection.
///
/// Only an earlier explicit positive project action permits masking. Leading
/// negations, discussion, contradictory file mentions and other exclusions
/// remain barriers. Original request bytes still carry every constraint.
pub fn selection_intent(value: &Value) -> String {
    let intent = normalize_developer_intent(value);
    // `selected` keeps the same code points as `intent` (spans are blanked with as many spaces),
    // so positions are carried as code-point indices.
    let mut selected: Vec<char> = intent.chars().collect();
    for m in source_preservation().finditer(&intent) {
        let start = intent[..m.start()].chars().count();
        let span = m.as_str().chars().count();
        let prefix: String = selected[..start].iter().collect();
        let other = format!("{}{}", &intent[..m.start()], &intent[m.end()..]);
        let path = m.name("path").unwrap_or("");
        let same_path = Re::compile(&format!(r"(?<![\w./-]){}(?![\w/-])", escape(path)), I).is_search(&other);
        if !excluded(&prefix)
            && !source_only(&prefix)
            && !same_path
            && pyre!(r"(?:[.;,:!?]\s*(?:(?:ma|but)\s+)?|\b(?:e|and|ma|but)\s+)$", I).is_search(&prefix)
            && dev_action().is_search(&prefix)
            && target().is_search(&prefix)
        {
            for c in &mut selected[start..start + span] {
                *c = ' ';
            }
        }
    }
    selected.into_iter().collect()
}

fn selection_str(text: &str) -> String {
    selection_intent(&Value::String(text.to_string()))
}

pub fn explicit(value: &Value) -> bool {
    let intent = selection_intent(value);
    !intent.is_empty()
        && !excluded(&intent)
        && !source_only(&intent)
        && dev_action().is_search(&intent)
        && target().is_search(&intent)
}

pub fn prerequisites(runtime: Option<&str>) -> Value {
    match runtime {
        Some("rust") => json!(["cargo", "rustc"]),
        Some("python") => json!(["python3"]),
        Some("node") => json!(["node"]),
        Some("shell") => json!(["bash"]),
        _ => json!([]),
    }
}

fn set_invalid(result: &mut Map<String, Value>) {
    result.insert("skill_error".into(), py::s("input_invalid"));
    result.insert("help".into(), py::s(tr(DEVELOPER_INPUT_HELP)));
}

fn unsupported() -> &'static Re {
    pyre!(concat!(r"\b(?:in|using|con|with)\s+(?:(?:go|golang|java|kotlin|swift|ruby|php)\b|(?:c\+\+|c#)(?!\w))|",
                  r"(?:\b(?:golang|java|kotlin|swift|ruby|php)\b|\bc(?:\+\+|#))\s+(?:program\w*|app\w*|script|tool|cli|library|server|game|project)\b"), I)
}

/// Retain a quoted filename while keeping examples, code and quoted
/// instructions out of delivery selection.
fn named_delivery_intent(request: &str) -> String {
    let filename = pyre!(r#"(['"`])((?:[\w-]+(?:[./][\w-]+)*)?\.[\w-]+)\1"#).sub(r"\2", request, 0);
    normalize_developer_intent(&py::s(&filename))
}

/// An archive's contents are a separate question from its position in
/// the sentence. Classify the first concrete object, ignoring punctuation,
/// articles, version numbers and modifiers. A tool used *to make* a report
/// is not a request for its source.
fn archive_has_sources(text: &str) -> bool {
    let item = pyre!(concat!(
        r"(?:[\w-]+(?:[./][\w-]+)*)?\.(?P<ext>[a-z][\w-]*)\b|",
        r"\b(?P<data>csv|xlsx?|pdf|json|documents?|documenti|dati|data|results?|risultati|reports?|",
        r"images?|immagini|photos?|foto|output|produced|generated|exported|prodott[ie]|generat[ie]|esportat[ie])\b|",
        r"\b(?:sources?|sorgent[ei]|code|codice|script|program(?:ma)?|app|cli|tool|utility|strumento|",
        r"command[- ]line|riga di comando|stdin|stdout|cargo|crate|workspace|modules?|moduli|python3?|node|javascript|typescript|ruby|lua|rust|bash|shell)\b"
    ), I);
    let Some(found) = item.search(text) else { return false };
    if let Some(ext) = found.name("ext") {
        return source_runtime(&ext.to_ascii_lowercase()).is_some();
    }
    found.name("data").is_none()
}

/// The archive can be the requested container in its own right. Identify
/// its role first, separately from how the person describes the software.
/// In particular the contents need not immediately follow the word "ZIP".
fn source_zip_container(request: &str) -> bool {
    let zip = pyre!(r"(?<![\w.])\.?zip\b", I);
    if !zip.is_search(request) {
        return false;
    }
    let previous = pyre!(r"\b(?:existing|current|previous|already|again|resend|esistente|attuale|precedente|già|di nuovo|rimanda\w*)\b", I);
    let definite = pyre!(r"\b(?:the|this|that|my|our|il|lo|questo|quello|mio|nostro) (?:(?:file|archivio|downloadable) )*$", I);
    // The article may identify the requested packaging, while the contents
    // introduce a new program. Require an actual handoff and a new object.
    // Existing downloads and references to definite contents remain retrievals.
    let handoff = pyre!(concat!(
        r"^(?:(?:please|per favore|puoi|potresti|can you|could you)\s+)*",
        r"(?:attach|send(?: me)?|give me|deliver|provide|return|(?:allega|manda|invia|consegna|restituisci)(?:mi)?|dammi|fammi avere)\s+",
        r"(?:the|il|lo)\s+(?:(?:file|archivio|downloadable)\s+)*$"
    ), I);
    let new_contents = pyre!(concat!(
        r"^\s+(?:(?:file|archive|scaricabile|da scaricare)\s+)*",
        r"(?:of|containing|with|for|di|con|contenente|per)\s+(?:a|an|one|un|una|uno)\s+"
    ), I);
    let input = pyre!(concat!(
        r"\b(?:read|open|parse|extract|unpack|use|process|from|attached|given|input|",
        r"leggi|apri|estrai|usa|elabora|dal|dallo|allegat[oa]|dat[oa]|ingresso)\b"
    ), I);
    let accessory = pyre!(r"^\s+(?:file\s+)?(?:reader|viewer|writer|extractor|parser|support|format|input|output)\b", I);
    let format = pyre!(concat!(
        r"^(?:(?:delivery|download|consegna)(?: format)?\s*[:=]?\s*)?",
        r"(?:(?:a|an|the|un|uno|lo|il|single|downloadable|file|archivio)\s+)*$"
    ), I);
    let standalone = pyre!(r"^(?: (?:file|archive|scaricabile|da scaricare))?(?:$|[.,;?!—:])", I);
    let source_as = pyre!(concat!(
        r"(?:\.(?P<ext>[a-z][\w-]*)|\b(?:script|program(?:ma)?|sources?|sorgent[ei]|project|progetto))",
        r"\s+(?:as|in|come|in formato)\s+(?:(?:a|an|un|uno|file|archivio|downloadable) )*$"
    ), I);
    zip.finditer(request).into_iter().any(|m| {
        let before = &request[..m.start()];
        let after = &request[m.end()..];
        let clause = before.rsplit_once([';', '!', '?', ',', '—']).map_or(before, |(_, tail)| tail);
        let clause = clause.rsplit_once(". ").map_or(clause, |(_, tail)| tail).trim_start();
        let subject = after.split(". ").next().unwrap_or("").split([';', '!', '?']).next().unwrap_or("");
        if previous.is_search(clause) || previous.is_search(subject)
            || (definite.is_search(clause) && !asks_changes(clause)
                && !(handoff.is_match(clause) && new_contents.is_match(subject) && archive_has_sources(subject)))
            || pyre!(r"\b(?:non|no|not|without|senza|don['’]t)\b", I).is_search(clause)
            || input.is_search(clause) || accessory.is_search(after) {
            return false;
        }
        if archive_has_sources(before) {
            // Software requested first: only a delivery format, not a feature
            // of the program or a file it will process.
            return (format.is_fullmatch(clause) && standalone.is_match(after))
                || source_as.search(clause).is_some_and(|target| {
                    !pyre!(r"\b(?:that|which|must|should|to|che|per)\b", I).is_search(&clause[..target.start()])
                        && target.name("ext").is_none_or(|ext| source_runtime(&ext.to_ascii_lowercase()).is_some())
                });
        }
        // A filename attached to the container describes that ZIP, not
        // its first member. Skip exactly one such name before examining
        // the contents, keeping nested archives and data requests intact.
        let label = pyre!(concat!(
            r"^\s+(?:(?:file|archive|scaricabile|da scaricare|to download)\s+)*",
            r"(?:named|called|chiamat[oa]|denominat[oa]|di nome|con nome)\s+",
            r"[\w-]+(?:\.[\w-]+)*\.zip(?=\s|[,.;:!?]|$)"
        ), I);
        let contents = label.match_(after).map_or(after, |m| &after[m.end()..]);
        // A runnable index inside the requested ZIP is source material.
        // Keep the entry next to the container so a later example cannot qualify it.
        archive_has_sources(contents) || (pyre!(
            r#"^\s+(?:(?:completo|scaricabile|file|archive)\s+)*(?:con|contenente|with|containing)\s+[`"“']?index\.html\b"#, I
        ).is_search(contents) && opens_browser_entry(subject))
    })
}

/// A delivery instruction can be a separate sentence, independent of how the
/// person described the build. Bind ZIP to the handoff, not to an archive that
/// the program reads or produces. The caller has already removed quoted data.
fn source_zip_handoff(request: &str) -> bool {
    if !pyre!(r"\bzip(?:pa\w*)?\b", I).is_search(request) {
        return false;
    }
    const SOURCE: &str = concat!(
        r"(?:(?:the|all|whole|entire|complete|il|lo|i|tutti|tutto|intero)\s+)*",
        r"(?:project|sources?|source (?:code|files)|code|script|program|app|progetto(?: completo)?|sorgenti|codice(?: sorgente)?|programma)"
    );
    const ZIP: &str = concat!(
        r"(?:(?:a|an|one|the|un|uno|lo|il|unico|single|downloadable|file|archivio|allegato|attachment)\s+)*",
        r"(?:(?:[\w-]+)?\.)?zip(?: (?:file|archive|attachment|allegato))?(?: scaricabile| da scaricare| to download)?"
    );
    const END: &str = r"(?=$|\s*[.;,!?:]|\s+(?:and|e|please|per favore|after|once)\b)";
    let delivery = pyre!(&format!(concat!(
        r"(?:^|[.;,!?:]\s*|\b(?P<join>and|e|then|poi)\s+)",
        r"(?:(?:please|per favore|finally|alla fine|al termine|poi|anche|also|can you|could you|puoi|potresti)\s+)*",
        r"(?:(?:zip(?: up)?|zippa)\s+(?:{source}|it|everything|tutto){end}|",
        r"(?P<verb>deliver|send(?: me)?|give me|(?:send|give) it to me|attach|provide|return|include|finish with|put|package|bundle|pack|",
        r"(?:consegna|invia|allega|restituisci|manda|passa|lascia|metti|includi)(?:mi|lo|melo|mela)?|dammi|dammelo|fammi avere|me l[oa] (?:passi|mandi|dai|alleghi|invii))\s+",
        r"(?:(?:also|anche|solo|just)\s+)?(?:(?P<item>{source}|it|everything|tutto)\s+)?",
        r"(?:(?:as|in|into|come|in formato|dentro)\s+)?{zip}",
        r"(?: (?:of|with|containing|including|di|del|dei|con|contenente|che contenga) (?P<contents>{source})\b|",
        r"(?P<other> (?:including|with|containing|con|contenente|inclus[ioae])\b)|{end}))"
    ), source = SOURCE, zip = ZIP, end = END), I);
    delivery.finditer(request).into_iter().any(|m| {
        // A standalone "send me the ZIP" may be asking for a previous download.
        let before = &request[..m.start()];
        if before.is_empty() {
            return false;
        }
        let named = m.name("item").is_some_and(|item|
            !matches!(item.to_ascii_lowercase().as_str(), "it" | "everything" | "tutto"));
        if named || m.name("contents").is_some() {
            return true;
        }
        // "Read a directory and return a ZIP" describes the interface.
        if m.name("join").is_some()
            && matches!(m.name("verb").unwrap_or("").to_ascii_lowercase().as_str(),
                "" | "put" | "send" | "return" | "include" | "attach" | "restituisci")
            && pyre!(r"\b(?:that|which|must|should|to|che|per)\b[^.;!?]*$", I).is_search(before) {
            return false;
        }
        if m.name("other").is_some() {
            return archive_has_sources(&request[m.end()..]);
        }
        // With an implicit object, require evidence of a software build.
        pyre!(r"\b(?:project|progetto|program(?:ma)?|script|cli|tool|utility|app|cargo|crate|workspace|sorgenti|sources?)\b", I)
            .is_search(before)
    })
}

/// The object of an explicit construction request is a source project. Its sample input,
/// report format and README are requirements of that project, not separate chat deliverables.
#[derive(Clone, Copy, PartialEq, Eq)]
enum ProjectDelivery { Sources, Zip }

/// An instruction to start a page is stronger evidence than a filename in sample data.
pub fn opens_browser_entry(request: &str) -> bool {
    pyre!(concat!(
        r#"\b(?:open(?:ing)?|launch(?:ing)?|double[- ]click(?:ing)?|aprire|apri|aprendo|doppio clic (?:su|sul))\s+(?:(?:the|il)\s+)?(?:file\s+)?[`"“']?index\.html\b|"#,
        r#"\bindex\.html[`"”']?\s+(?:da aprire|to open)(?:\s+(?:offline|localmente|locally|nel browser|in (?:my |the |a )?browser)\b|(?=\s*[.,;!?]|$))"#
    ), I).is_search(request)
}

fn source_project_delivery(request: &str) -> Option<ProjectDelivery> {
    if source_zip_container(request) {
        return Some(ProjectDelivery::Zip);
    }
    let creation = pyre!(concat!(
        r"^(?:(?:please|per favore|puoi|potresti|can you|could you)\s+)*",
        r"(?:build|create|make|write|implement|develop|scaffold|generate|prepare|crea(?:mi|re)?|scrivi(?:mi)?|prepara(?:mi|re)?|",
        r"mi (?:fai|crei|prepari)|realizza(?:mi)?|costruisci(?:mi)?|implementa|sviluppa)\s+(?:me\s+)?",
        r"(?:(?:e|and)\s+(?:consegna(?:mi)?|invia(?:mi)?|deliver|send|return)\s+)?",
        r"(?:(?:a|an|the|un|uno|una|lo|il)\s+)?"
    ), I).match_(request)?;
    let subject = &request[creation.end()..];
    let object = pyre!(concat!(
        r"^(?:(?:just|only|solo|soltanto) )?(?:(?:un|uno|una|a|an|the) )?",
        r"(?:(?:nuovo|piccolo|semplice|new|small|simple|tiny|complete|multi[- ]?file)\s+)*",
        r"(?:(?!existing\b|current\b|this\b|that\b|my\b|nostro\b|mio\b|tuo\b)[\w.+#-]+(?: \d+(?:\.\d+)*)?\s+)?",
        r"(?P<noun>project|progetto|workspace|crate|package|pacchetto|program|programma|script|app|cli|tool|strumento|utility)\b",
        r"(?!\s+(?:esistente|attuale|proposal|plan|brief|description|report|documentation)\b)"
    ), I).match_(subject)?;
    let multiple_sources = pyre!(r"\b(?:multi[- ]?file|modules|moduli|crates|source files|sorgenti)\b", I).is_search(request);
    // The format must modify the program itself, not a verb describing what it saves.
    let format = pyre!(concat!(
        r"^ (?:(?:in )?(?:python3?|node(?:\.js)?|javascript|rust|cargo|bash|shell)(?: [0-9]+(?:\.[0-9]+)*)? )?",
        r"(?:(?:da scaricare|scaricabile|to download) )?",
        r"(?:in(?: formato)?|as|come) (?:(?:a|un|uno|file|archivio) )*\.?zip\b"
    ), I);
    let archive = format.is_match(&subject[object.end()..]) || source_zip_handoff(request);
    let project_noun = matches!(object.name("noun")?.to_ascii_lowercase().as_str(),
                                "project" | "progetto" | "workspace" | "crate" | "package" | "pacchetto");
    if !project_noun && !multiple_sources && !archive { return None; }
    // A project can be non-technical. Only route it directly with positive software evidence.
    let software = pyre!(r"\b(?:cargo|crate|cli|unittest|unit tests?|test suite|source code|codice sorgente|readme)\b", I);
    let first_clause = request.split(['.', ';', ':', '\n']).next().unwrap_or("");
    if !(multiple_sources || software.is_search(request) || names_runtime(first_clause)
        || (archive && opens_browser_entry(request))) { return None; }
    Some(if archive { ProjectDelivery::Zip } else { ProjectDelivery::Sources })
}

fn construction_request(intent: &str) -> Option<&str> {
    let request = implementation_clause(intent);
    let polite = pyre!(r"(?:^|[.!?]\s+)(?:puoi|potresti|can you|could you|mi (?:fai|crei|prepari)|me lo)\b", I);
    (!request.ends_with('?') || polite.is_search(request)).then_some(request)
}

pub fn source_project_request(request: &str) -> bool {
    let current = after_follow(request);
    let intent = if current.to_ascii_lowercase().contains("zip") {
        named_delivery_intent(current)
    } else {
        normalize_developer_intent(&py::s(current))
    };
    construction_request(&intent).and_then(source_project_delivery).is_some()
}

/// An explicitly requested source-project ZIP. A mention of an archive the program reads
/// or generates, and a request to reattach a saved ZIP, do not establish this contract.
pub fn project_archive_request(request: &str) -> bool {
    let current = after_follow(request);
    if !current.to_ascii_lowercase().contains("zip") {
        return false;
    }
    let intent = named_delivery_intent(current);
    construction_request(&intent).is_some_and(|request| {
        source_zip_handoff(request) || source_project_delivery(request) == Some(ProjectDelivery::Zip)
    })
}

/// An explicit request to create one script or source file. Match the object being created:
/// reading one input file, or asking for a document file, says nothing about the project scope.
pub fn single_source_request(request: &str) -> bool {
    let pattern = pyre!(concat!(
        r"^\s*(?:(?:please\s+)?(?:write|create|make|build|generate)\s+(?:me\s+)?(?:a\s+single|one)\s+",
        r"((?:[\w.+#-]+\s+)?(?:script|file))(?:[.,:;!?]|$|\s+(?:that|which|to|named|called|for)\b)|",
        r"(?:scrivi(?:mi)?|crea(?:mi)?|genera(?:mi)?)\s+un\s+(?:singolo|unico|solo)\s+",
        r"((?:script|file)(?:\s+[\w.+#-]+)?)(?:[.,:;!?]|$|\s+(?:che|per|chiamato)\b))"), I);
    let Some(found) = pattern.search(request) else { return false };
    let object = found.group(1).or_else(|| found.group(2)).unwrap_or_default().to_lowercase();
    object.split_whitespace().any(|word| matches!(word,
        "script" | "source" | "sorgente" | "python" | "python3" | "rust" | "javascript" |
        "typescript" | "node" | "node.js" | "shell" | "bash" | "zsh" | "sh"))
}

/// A request that describes the new command-line deliverable itself as small. The actor can
/// plan and test it directly, including asking a question when a requirement is unclear.
pub fn small_cli_request(request: &str) -> bool {
    pyre!(concat!(
        r"^\s*(?:(?:please\s+)?(?:write|create|make|build|generate)\s+(?:me\s+)?a\s+",
        r"(?:small|simple|tiny)\s+(?:[\w.+#-]+\s+)?(?:cli|command[- ]line\s+(?:tool|utility|program))|",
        r"(?:scrivi(?:mi)?|crea(?:mi)?|realizza(?:mi)?|prepara(?:mi)?)\s+un(?:a|o)?\s+",
        r"(?:piccol[oa]|semplice)\s+(?:cli|(?:strumento|programma|utility|tool)(?:\s+[\w.+#-]+)?\s+(?:da|a)\s+riga\s+di\s+comando))\b"
    ), I).is_search(request)
}

/// Interpreters with a syntax-only check for the original source. Terminal execution still
/// uses the workspace's normal permissions, including its allowlist at fenced levels.
pub struct InterpretedCli {
    pub runtime: &'static str,
    pub title: &'static str,
    pub extension: &'static str,
    pub syntax: &'static [&'static str],
}

const INTERPRETED_CLI: &[InterpretedCli] = &[
    InterpretedCli { runtime: "lua", title: "Lua", extension: "lua", syntax: &["luac", "-p"] },
    InterpretedCli { runtime: "ruby", title: "Ruby", extension: "rb", syntax: &["ruby", "--disable-gems", "-c"] },
];

pub fn interpreted_cli(runtime: &str) -> Option<&'static InterpretedCli> {
    INTERPRETED_CLI.iter().find(|cli| cli.runtime == runtime)
}

pub fn cli_for_extension(extension: &str) -> Option<&'static InterpretedCli> {
    INTERPRETED_CLI.iter().find(|cli| cli.extension == extension)
}

/// Recognize a single swapped pair of ASCII letters, without fuzzy matching ordinary prose.
fn transposed(word: &str, expected: &str) -> bool {
    let (a, b) = (word.as_bytes(), expected.as_bytes());
    if a.len() != b.len() { return false; }
    let Some(i) = a.iter().zip(b).position(|(a, b)| a != b) else { return false; };
    i + 1 < a.len() && a[i] == b[i + 1] && a[i + 1] == b[i] && a[i + 2..] == b[i + 2..]
}

/// Limit spelling recovery to the requested object's name ("a LANGUAGE script", "un programma
/// in LANGUAGE"). An input file or quoted example later in the request cannot select a stack.
fn transposed_stack(intent: &str) -> Option<&'static str> {
    let head = pyre!(concat!(r"^\s*(?:(?:please|per favore)\s+)?(?:[a-z]+\s+){0,2}?(?:a|an|un|una|uno)\s+",
        r"(?:(?:small|simple|tiny|piccol[oa]|semplice)\s+)?([a-z]+)\s+(?:(?:in|using|con)\s+)?([a-z]+)\b"), I).search(intent)?;
    let left = head.group(1)?.to_ascii_lowercase();
    let right = head.group(2)?.to_ascii_lowercase();
    let artifact = |word: &str| ["script", "program", "programma", "tool", "utility", "cli", "project", "progetto", "app"]
        .iter().any(|name| word == *name || transposed(word, name));
    let language = if artifact(&right) { &left } else if artifact(&left) { &right } else { return None };
    ["python", "node", "rust", "shell"].into_iter().find(|name| transposed(language, name))
}

const CLI_ACTION: &str = r"(?:write|create|make|build|generate|add|i\s+(?:also\s+)?(?:need|want)|aggiungi|scrivi(?:mi)?|crea(?:mi)?|prepara(?:mi)?|realizza(?:mi)?|fammi|mi\s+serve|vorrei)";
const LANGUAGE_NAME: &str = r"[a-z][a-z0-9]*(?:[.-][a-z0-9]+)*(?:\+\+|#)?";

/// Ignore a leading workspace address only when it introduces an instruction. This changes
/// neither the text given to the actor nor the name used to bind the project.
fn implementation_clause(intent: &str) -> &str {
    let location = pyre!(r"^\s*(?:in|inside|within|nel|nello|nella)\s+(?:(?:the|this|my|our|il|la|quest[oa])\s+)?(?:project|folder|directory|workspace|progetto|cartella)\b", I);
    let Some(prefix) = location.match_(intent) else { return intent };
    let rest = &intent[prefix.end()..];
    let action = pyre!(&format!(r"\b(?:(?:please|per favore)\s+)?{CLI_ACTION}\b"), I);
    let Some(command) = action.search(rest) else { return intent };
    let address = rest[..command.start()].trim();
    if address.split_whitespace().count() <= 1 || address.ends_with([',', ';', ':', '.']) {
        &rest[command.start()..]
    } else {
        intent
    }
}

/// Only an explicit implementation instruction can override a reopened project's source language.
pub fn declared_cli_runtime(request: &str) -> Option<&'static str> {
    let intent = selection_str(after_follow(request));
    declared_cli(implementation_clause(&intent)).ok()?.or_else(|| handoff_runtime(request))
}

#[derive(Debug)]
struct MultipleImplementations;

fn requested_language(language: &str, explicit: bool) -> Option<&'static str> {
    let language = language.to_ascii_lowercase();
    if let Some(cli) = interpreted_cli(&language) {
        Some(cli.runtime)
    } else {
        match named_runtimes(&format!("{language} script")).as_slice() {
            &[runtime] => Some(runtime),
            [] if explicit => Some("generic"),
            _ => None,
        }
    }
}

fn declared_cli(intent: &str) -> Result<Option<&'static str>, MultipleImplementations> {
    if let Some(language) = transposed_stack(intent) { return Ok(Some(language)); }
    // Bind the object the person asks to create. An input script, a filename in a quoted
    // example, or the language of a tool invoked by a Python program doesn't change its runtime.
    let direct = pyre!(&format!(concat!(
        r"(?:^|[.!?;]\s+)\s*(?:(?:please|per favore)\s+)?{action}\s+",
        r"(?:(?:me|mi)\s+)?(?:(?:a|an|one|un|una|uno)\s+)?(?:(?:small|simple|tiny|single|standalone|piccol[oa]|semplice|singolo|unico)\s+)*",
        r"(?:(?:(?:command[- ]line|cli)\s+)?(?:script|program|tool|utility|cli|programma)\s+(?:(?P<binding>in|using|con)\s+)?(?P<suffix>{lang})(?![\w+#-])|",
        r"(?P<prefix>{lang})\s+(?:(?:command[- ]line|cli)\s+)?(?:script|program|tool|utility|cli)\b)"
    ), action = CLI_ACTION, lang = LANGUAGE_NAME), I).search(intent);
    let declared = direct.as_ref().and_then(|m| {
        let prefix = m.name("prefix");
        // "a drawing tool" names a purpose. A language the host doesn't recognize
        // is explicit when bound by "using/in", or named on a script or CLI.
        let binds_unknown = m.name("binding").is_some_and(|v| v.eq_ignore_ascii_case("in") || v.eq_ignore_ascii_case("using"))
            || (prefix.is_some() && pyre!(r"\b(?:script|cli|command[- ]line)\b", I).is_search(m.as_str()));
        requested_language(prefix.or_else(|| m.name("suffix"))?, binds_unknown)
    });
    if let (Some(first), Some(m)) = (declared, direct) {
        // Only a second object coordinated directly with the requested program is another
        // implementation. A relative clause can mention any number of inputs or dependencies.
        let second = pyre!(&format!(concat!(
            r"^\s+(?:and|e)\s+(?:(?:a|an|one|un|una|uno)\s+)?",
            r"(?:(?:script|program|programma|tool|utility|cli)\s+(?:(?P<binding>in|using|con)\s+)?(?P<suffix>{lang})(?![\w+#-])|",
            r"(?P<prefix>{lang})\s+(?P<noun>script|program|programma|tool|utility|cli|one)\b|",
            r"(?P<ellipsis>{lang})(?=\s+(?:per|che|to|that)\b|\s*[.,;!?]|\s*$))"
        ), lang = LANGUAGE_NAME), I).search(&intent[m.end()..]);
        if let Some(next) = second {
            let language = next.name("prefix").or_else(|| next.name("suffix")).or_else(|| next.name("ellipsis"));
            if let Some(language) = language {
                let bound = next.name("binding").is_some() || matches!(next.name("noun"), Some("script" | "cli"));
                let other = requested_language(language, bound);
                let first_language = m.name("prefix").or_else(|| m.name("suffix"));
                if other.is_some_and(|other| other != first || (first == "generic" && first_language != Some(language))) {
                    return Err(MultipleImplementations);
                }
            }
        }
        if first != "generic" { return Ok(declared); }
    }
    // A standalone implementation directive, independent of how the preceding task is worded.
    let directive = pyre!(&format!(r"(?:^|[.!?;])\s*(?:use|usa|utilizza)\s+({LANGUAGE_NAME})\s*(?:[.!?]|$)"), I).search(intent);
    Ok(directive.and_then(|m| requested_language(m.group(1)?, true)).or(declared))
}

fn handoff_runtime(request: &str) -> Option<&'static str> {
    named_source_declaration(request)?.1
}

pub fn source_runtime(extension: &str) -> Option<&'static str> {
    match extension {
        "rs" => Some("rust"),
        "js" | "mjs" | "cjs" | "ts" => Some("node"),
        "py" => Some("python"),
        "sh" | "bash" | "zsh" => Some("shell"),
        ext => cli_for_extension(ext).map(|cli| cli.runtime),
    }
}

fn cli_selection(intent: &str) -> Result<Option<&'static str>, MultipleImplementations> {
    let intent = implementation_clause(intent);
    Ok(declared_cli(intent)?.or_else(|| handoff_runtime(intent)).or_else(|| (named_runtimes(intent).is_empty() && unsupported().is_search(intent)).then_some("generic")))
}

fn requested_cli(intent: &str) -> Option<&'static str> {
    cli_selection(intent).ok().flatten()
}

/// The requested interface, independently of the language guessed by the router.
pub fn requests_cli(request: &str) -> bool {
    let intent = selection_str(before_follow(request));
    if requests_window_ui(&intent) {
        return false;
    }
    pyre!(r"\b(?:cli|command[- ]line|riga\s+di\s+comando|terminal\s+(?:tools?|programs?|utilit(?:y|ies)|apps?)|(?:from|in|nel|dal|da)\s+(?:(?:the|un|il)\s+)?terminal[e]?)\b", I).is_search(&intent)
        || pyre!(concat!(r"\b(?:write|make|create|build|generate|want|need|scrivi(?:mi)?|crea(?:mi)?|fammi|prepara(?:mi)?|serve|vorrei)\s+",
                         r"(?:me\s+)?(?:(?:a|an|one|un|uno)\s+)?(?:(?:small|simple|tiny|piccolo|semplice)\s+)?(?:[a-z0-9]+\s+)?script\b"), I).is_search(&intent)
}

pub fn names_runtime(request: &str) -> bool {
    let intent = selection_str(request);
    !named_runtimes(&intent).is_empty() || requested_cli(&intent).is_some() || unsupported().is_search(&intent)
}

pub fn known_runtime(name: &str) -> bool {
    matches!(name, "rust" | "python" | "node" | "shell" | "generic") || interpreted_cli(name).is_some()
}

fn named_runtimes(intent: &str) -> Vec<&'static str> {
    [
        // A project named by its toolchain («a cargo project», «un pacchetto npm»), not a mention («svuota la cache di npm»).
        ("rust", pyre!(r"\brust\b|\bcargo\s+(?:project|package|crate|workspace)s?\b|\b(?:progett\w*|pacchett\w*|project|package)\s+cargo\b", I).is_search(intent)),
        // The language or one of its libraries («use pandas»: collaudo ce4ad10e, a pandas analysis became a page).
        ("python", pyre!(r"\b(?:python(?:3)?|pandas|numpy|matplotlib|scipy|pytest|flask|django|fastapi|tkinter|pygame)\b", I).is_search(intent)),
        ("node", pyre!(r"\b(?:node(?:\.js)?|javascript|typescript|react|vue|svelte|express|jest|vitest)\b|\bnpm\s+(?:project|package|module|library)s?\b|\b(?:progett\w*|pacchett\w*|modul\w*|librer\w*|project|package)\s+npm\b", I).is_search(intent)),
        // A bash, zsh or sh script (collaudo-unica, 2026-11-25: it became Python).
        // The script asked for, not a mention: «uno script bash», «a zsh script», «in bash» (a `.sh` file
        // read by a Python program or «runs bash commands» is not one).
        ("shell", pyre!(r"\bscripts?\s+(?:di\s+|della\s+|in\s+)?(?:shell|bash|zsh|sh)\b|\b(?:shell|bash|zsh|sh)\s+scripts?\b|\b(?:in|con|using|with)\s+(?:bash|zsh)\b|\b(?:un|uno)\s+(?:bash|zsh)\b(?!\s+comand)|\ban?\s+(?:bash|zsh)\s+one\b", I).is_search(intent)),
    ]
    .into_iter()
    .filter_map(|(runtime, found)| found.then_some(runtime))
    .collect()
}

/// A request for a program with a native window of its own («an app with a native mac window», «un'app
/// desktop … in una finestra»), not a web page and not a command line. The chat's rule route has no
/// classifier to say so (routing corpus, 2026-11-26: such requests got a Python script, or a Rust
/// program with no window to start). «Mostra»/«show» alone is not one (0.2.8: a CLI that shows groups).
pub fn asks_for_window(request: &str) -> bool {
    let intent = selection_str(request);
    requests_window_ui(&intent) && !pyre!(r"\b(?:python|node(?:\.js)?|javascript|typescript|react)\b", I).is_search(&intent)
}

fn mentions_native_window(intent: &str) -> bool {
    pyre!(concat!(r"\bfinestr\w*|\b(?:a|an|one|its|own|the|with|separate)\s+(?:\w+\s+){0,2}window\b|\bwindowed\b|\bwindow\s+app|",
                  r"\b(?:desktop|native|nativ[ao])\s+(?:app\w*|applicazion\w*|program\w*|gui)\b|",
                  r"\b(?:app\w*|applicazion\w*|programm\w*)\s+(?:desktop|nativ[ao]|native)\b|\bmenu\s*bar\b|\bbarra\s+dei\s+menu\b|\bgui\b"), I)
        .is_search(intent)
}

/// A web page, web app, site or browser named and no native window: what is made is seen in a browser.
fn names_web_ui(intent: &str) -> bool {
    pyre!(r"\b(?:html|web|webapp|webpage|website|sito|browser|page|pages|pagina|pagine)\b", I).is_search(intent) && !mentions_native_window(intent)
}

/// A browser application as the object of a creation request, independent of the runtime
/// and single-file recipe. Accept a named project and its target platform in the opening
/// phrase. A service for a web app or a script reading browser data needs no page.
pub fn requests_web_app(request: &str) -> bool {
    pyre!(&format!(concat!(
        r"^\s*(?:(?:please|can you|could you|per favore|puoi)\s+)*(?:{action}|develop|design|implement|sviluppa(?:mi)?|costruisci(?:mi)?)\s+",
        r"(?:(?!(?:for|from|of|to|per|di|da|cli|api|backend|script|server|service|servizio|without|senza|not|non)\b)",
        r"[\w+-]+(?:\.[\w+-]+)*,?\s+){{0,8}}",
        r"(?:(?:un['’])?(?:web[ -]?(?:app|application|page|game)|(?:app|applicazione|pagina|gioco)\s+web|browser[ -](?:game|app|application|page|project))|",
        r"(?:(?:in|for)\s+(?:(?:the|a|an|my|your|any)\s+)?|(?:nel|per il|in un)\s+)browser",
        r"(?![- ](?:histor(?:y|ies)|bookmarks?|profiles?|caches?|storage|cookies?|logs?|extensions?|settings|tabs?|windows?)\b))\b",
        r"(?!\s+(?:api|backend|cli|server|service|servizio)\b)"
    ), action = CLI_ACTION), I).is_search(request)
}

fn requests_window_ui(intent: &str) -> bool {
    mentions_native_window(intent)
        && !pyre!(concat!(r"\b(?:html|pagina|page|browser|web|sito|website|webapp|terminale|terminal|riga\s+di\s+comando|",
                          r"command[- ]line|cli)\b"), I).is_search(intent)
}

/// A request to make a picture, a chart, a GIF, an animation, a sound or a video as a file (live test
/// 2026-11-30, item 8: «Make a JPEG chart of these numbers…» went to a one-off command that could only
/// print matplotlib's version). Such a file needs a short script written and run: the project job, by
/// rule, and never an HTML page or a one-off command. A question («how do I make a chart?»), a page or
/// an interactive thing is not one.
pub fn asks_for_media_file(request: &str) -> bool {
    let intent = selection_str(request);
    let make = pyre!(concat!(
        r"\b(?:make|create|generate|draw|render|plot|produce|build|write|give\s+me|i\s+(?:want|need)|",
        r"mi\s+serv(?:e|ono)(?=\s+(?:un[ao]?|il|la|i|gli|le|due|dei|delle|del)\b)|fammi|fai|crea|creami|genera|generami|disegna|disegnami|prepara|preparami|realizza|realizzami|produci|voglio|vorrei)\b"), I);
    let format = pyre!(r"\b(?:jpe?g|png|gif|webp|svg|bmp|tiff?|ico|mp4|mov|webm|avi|mkv|wav|mp3|ogg|flac|m4a|aiff)\b", I);
    let noun = pyre!(concat!(
        r"\b(?:image|images|immagin[ei]|picture|pictures|chart|charts|grafic[oi]|plot|istogramma|histogram|bar\s+chart|",
        r"video|videos|audio|clip|sound\s+file|file\s+audio|suono|jingle|ringtone|suoneria|",
        r"(?:animated|animat[ao])\s+(?:gif|image|immagine)|(?:animation|animazione)\s+(?:as|in|come)\s+(?:a\s+|un\s+)?(?:gif|video|file))\b"), I);
    let interface = pyre!(concat!(r"\b(?:interactive|interattiv\w*|html|web|page|pagina|app|dashboard|sito|website|",
                                  r"script|programm\w*|program|tool|strumento)\b"), I);
    // What is made: the words after the first make verb up to the first clause word. A picture, sound or
    // video kind named there is the file, whatever interface it is for (live test 2026-11-30, item 27:
    // «Make a 512 by 512 app icon PNG…» became a page because of «app»); «an app that converts PNG…», «a PNG
    // viewer app» (the interface after the kind is what is made) and «a PNG to JPEG converter» are not.
    let clause = pyre!(r"[,;:!?]|\.(?!\w)|\b(?:with|that|which|who|where|to|for|from|of|about|showing|using|in|on|con|che|per|di|da|dove|su|sul|sulla)\b", I);
    let conversion = pyre!(r"\b(?:jpe?g|png|gif|webp|svg|bmp|tiff?|ico|mp4|mov|webm|avi|mkv|wav|mp3|ogg|flac|m4a|aiff)\s+(?:to|into)\s+\w", I);
    let polite = pyre!(r"^(?:puoi|potresti)\s+(?:creare|crearmi|generare|generarmi|preparare|prepararmi|realizzare|realizzarmi|farmi)\b", I).search(&intent);
    let Some(verb) = polite.clone().or_else(|| make.search(&intent)) else { return false };
    if intent.trim_end().ends_with('?') && polite.is_none()
        && !pyre!(r"^\s*(?:(?:can|could|would)\s+you(?:\s+please)?|please)\s*$", I).is_match(&intent[..verb.start()])
    {
        return false;
    }
    // «vorrei che mi realizzassi un video…» (C7): after a wish and «che» the verb that follows names what is
    // made, in the subjunctive too; a wish whose next verb makes nothing («che mi spiegassi…») asks for no file.
    let wish = pyre!(r"^(?:voglio|vorrei)$", I).is_match(verb.as_str()) && pyre!(r"^\s+che\b", I).is_match(&intent[verb.end()..]);
    // Each coordinated verb names its own object («che mi realizzassi X e producessi un video»).
    let objects: Vec<&str> = if wish {
        let wished = pyre!(concat!(
            r"\b(?:crei|creassi|generi|generassi|faccia|facessi|disegni|disegnassi|prepari|preparassi|realizzi|realizzassi|",
            r"produca|producessi|scriva|scrivessi|renderizzi|renderizzassi)\b"), I);
        let after = &intent[verb.end()..];
        let verbs = wished.finditer(after);
        verbs.iter().enumerate().map(|(i, v)| &after[v.end()..verbs.get(i + 1).map_or(after.len(), |n| n.start())]).collect()
    } else {
        vec![&intent[verb.end()..]]
    };
    let is_media_object = |object: &str| {
        let head = clause.search(object).map_or(object, |cut| &object[..cut.start()]);
        if format.search(head).is_some_and(|kind| !interface.is_search(&head[kind.end()..])) {
            return !conversion.is_search(object);
        }
        if interface.is_search(head) {
            return false;
        }
        // A media noun is the object of the request, not the subject of an invoice or report.
        // The output may also be explicit after the subject: "a diagram of the site as a PNG".
        let output = pyre!(r"\b(?:as|in|come)\s+(?:(?:a|an|un|una)\s+)?$", I);
        ((verb.as_str().eq_ignore_ascii_case("plot") || noun.is_search(head)) && named_text_kind(request).is_none())
            || [format, noun].iter().any(|pattern| pattern.finditer(object).iter().any(|kind| output.is_search(&object[..kind.start()])))
    };
    // A generic attachment list introduces the objects that follow its delimiter.
    let attachments = pyre!(concat!(
        r"^\s*(?:(?:the|some|these|following|two|three|both|i|gli|dei|questi|seguenti|due|tre|\d+)\s+)*",
        r"(?:downloadable\s+)?(?:attachments?|files?|allegat[oi])",
        r"(?:\s+(?:to\s+download|da\s+scaricare|scaricabili|separat[ei]|separate))?\s*[:,—–-]\s*"), I);
    objects.into_iter().any(|rest| {
        if let Some(list) = attachments.search(rest) {
            let next_item = pyre!(r"(?:,\s*(?:(?:and|e)\s+)?|\s+(?:and|e)\s+)(?=(?:un[ao]?|a|an|the|il|la)\s)", I);
            return next_item.split_str(&rest[list.end()..], 0).iter().any(|item| is_media_object(item));
        }
        is_media_object(rest)
    })
}

/// A request to make a file only a program can produce: a database (SQLite), an archive (zip, tar), a
/// binary data file (live test 2026-11-30, item 19: «Create a SQLite database of a small library…» went to a
/// one-off command that printed nothing and made no file). Not a question, an app or a page that keeps its
/// data in one (that is a project), nor an SQL text file (the file tool writes that).
pub fn asks_for_data_file(request: &str) -> bool {
    let intent = selection_str(request);
    if intent.trim_end().ends_with('?') {
        return false;
    }
    let make = pyre!(concat!(
        r"\b(?:make|create|generate|build|produce|write|give\s+me|i\s+(?:want|need)|pack|package|",
        r"fammi|fai|crea|creami|genera|generami|prepara|preparami|realizza|realizzami|produci|voglio|vorrei|impacchetta)\b"), I);
    let made = pyre!(concat!(
        r"(?:\.(?:db|sqlite3?|zip|tar|tgz|gz|7z|bin|npy|parquet)\b|",
        r"\b(?:sqlite\d?(?:\s+(?:database|db|file))?|(?:database|db|banca\s+dati)\s+sqlite\d?|",
        r"(?:zip|tar|tarball|gzip|7z)\s+(?:archive|file)s?|(?:archivio|archivi|file)\s+(?:zip|tar|gzip|7z|compress\w*)|",
        r"archivio\s+(?:zip|tar)|tarball|tar\.gz|binary\s+(?:data\s+)?file|file\s+binari[oa]|",
        r"(?:a|an|un|uno)\s+(?:zip|tar|db)\b))"), I);
    let interface = pyre!(concat!(r"\b(?:interactive|interattiv\w*|html|web|page|pagina|app|apps|dashboard|sito|website|server|api|",
                                  r"script|programm\w*|program|tool|strumento|backend)\b"), I);
    let Some(verb) = make.search(&intent) else { return false };
    let rest = &intent[verb.end()..];
    let clause = pyre!(r"[,;:!?]|\.(?!\w)|\b(?:with|that|which|for|from|of|about|on|con|che|per|di|da|su|sul|sulla)\b", I);
    let head = clause.search(rest).map_or(rest, |cut| &rest[..cut.start()]);
    made.is_search(head) && !interface.is_search(head) && !source_project_request(request)
}

/// The text file kind a request names in what is made (live test 2026-11-30, item 32: «Make a Jupyter
/// notebook that … plots it» became a page): its extension, or None. What is made is read as in
/// [`asks_for_media_file`]: the words after the first make verb up to the first clause word, with no
/// interface named after the kind («a GPX viewer app»). A kind counts by an extension written with its
/// period («.dot»), next to «file» («an SRT file», «un file SRT»), by an extension that is no other word
/// («ipynb», «GeoJSON»), or by its tool's name beside a word for a file («a Jupyter notebook», «a LaTeX
/// document»). Such a file is text the chat writes, never a page.
pub fn named_text_kind(request: &str) -> Option<&'static str> {
    const KINDS: [(&str, &str); 27] = [
        ("ipynb", "ipynb"), ("jupyter", "ipynb"), ("srt", "srt"), ("vtt", "vtt"), ("ics", "ics"), ("icalendar", "ics"), ("vcf", "vcf"),
        ("vcard", "vcf"), ("geojson", "geojson"), ("gpx", "gpx"), ("kml", "kml"), ("graphviz", "dot"), ("dot", "dot"), ("gv", "dot"),
        ("latex", "tex"), ("tex", "tex"), ("bibtex", "bib"), ("bib", "bib"), ("sql", "sql"), ("sh", "sh"), ("py", "py"), ("tsv", "tsv"),
        ("toml", "toml"), ("ini", "ini"), ("m3u", "m3u"), ("m3u8", "m3u8"), ("plist", "plist"),
    ];
    // Words that are also other words, or code: only with their period or next to «file».
    const PLAIN: [&str; 9] = ["dot", "gv", "tex", "bib", "sql", "sh", "py", "toml", "ini"];
    // A tool's or a format's name says the file only beside a word for one («a Jupyter notebook», «a LaTeX
    // document»), not «a LaTeX formula» or «a Jupyter kernel».
    const NAMES: [&str; 6] = ["jupyter", "icalendar", "vcard", "graphviz", "latex", "bibtex"];
    const FILE_NOUNS: [&str; 10] = ["file", "notebook", "document", "documento", "diagram", "diagramma", "graph", "grafo", "calendar", "card"];
    // A file named by what it holds rather than by its extension («a calendar file», «un file di sottotitoli»):
    // that kind only with «file» in what is made, other words between included («a contact card file»), or with an
    // import named («a calendar I can import», «un biglietto da visita da importare»); a phrase for the file
    // itself (true: a contact card, a vCard, «una scheda contatto», a calendar invite or event) needs neither. A
    // business card («un biglietto da visita») may be a printed design, so it needs one. Never with an interface
    // anywhere in what is made, nor a technology anywhere in the request («a contact card component in React»).
    // Live 2026-11-30, item 36: «a calendar file I can import» became printed dates; acceptance 9e001bfa, item 37:
    // «a contact card file» reached the classifier and became a contact web page.
    const DESCRIBED: [(&str, &str, bool); 14] = [
        ("calendar", "ics", false), ("calendario", "ics", false), ("contacts", "vcf", false), ("contact", "vcf", false),
        ("contatti", "vcf", false), ("contatto", "vcf", false), ("subtitles", "srt", false), ("subtitle", "srt", false),
        ("sottotitoli", "srt", false), ("sottotitolo", "srt", false), ("playlist", "m3u", false), ("businesscard", "vcf", false),
        ("contactcard", "vcf", true), ("calendarevent", "ics", true),
    ];
    // Phrases read as one described word above, before the clause cut («un evento di calendario»).
    let phrases: [(&Re, &str); 3] = [
        (pyre!(r"\b(?:contacts?\s+cards?|v-?cards?|sched[ae]\s+(?:(?:di|del|dei)\s+)?contatt[oi])\b", I), "contactcard"),
        (pyre!(concat!(r"\b(?:calendar\s+(?:invites?|invitations?|events?|entry|entries|appointments?)|",
                       r"(?:invit[oi]|event[oi]|appuntament[oi])\s+(?:(?:di|del|nel|sul|per\s+il)\s+)?calendario)\b"), I), "calendarevent"),
        (pyre!(r"\b(?:business\s+cards?|bigliett[oi]\s+da\s+visita)\b", I), "businesscard"),
    ];
    let intent = selection_str(request);
    if intent.trim_end().ends_with('?')
        && !pyre!(r"^\s*(?:(?:can|could|would)\s+you|puoi|potresti|mi\s+(?:prepari|fai|scrivi))\b", I).is_search(&intent)
    {
        return None;
    }
    let make = pyre!(concat!(
        r"\b(?:make|create|generate|write|prepare|produce|build|give\s+me|i\s+(?:want|need)|",
        r"fammi|fai|crea|creami|genera|generami|scrivi|scrivimi|prepara|preparami|realizza|realizzami|produci|mi\s+serve|voglio|vorrei)\b"), I);
    let clause = pyre!(r"[,;:!?]|\.(?!\w)|\b(?:with|that|which|who|where|to|for|from|of|about|showing|using|in|on|con|che|per|di|da|dove|su|sul|sulla)\b", I);
    let interface = pyre!(concat!(r"\b(?:interactive|interattiv\w*|html|web|page|pagina|app|apps|dashboard|sito|website|",
                                  r"script|programm\w*|program|tool|strumento|viewer|editor|player|converter|convertitore|",
                                  r"forms?|modul[oi]|design|layout|mockup|widgets?|component\w*|componente|ui|importer)\b"), I);
    let technology = pyre!(concat!(r"\b(?:html|css|react|vue|svelte|angular|swiftui|javascript|typescript|tailwind|",
                                   r"widgets?|component\w*|componente|ui|frontend|front-end)\b"), I);
    let import = pyre!(r"\b(?:import|imported|importing|importable|importar\w*|importabil\w*|rubrica|address\s+book)\b", I);
    let verb = make.search(&intent)?;
    // «un file di calendario» names the file as «a calendar file» does: the «di» is not a clause there.
    let mut rest = pyre!(r"\bfile\s+(?:di|del|dei|degli|delle)\s+", I).sub("file ", &intent[verb.end()..], 1);
    for (phrase, kind) in phrases {
        rest = phrase.sub(kind, &rest, 0);
    }
    let rest = rest.as_str();
    let head = clause.search(rest).map_or(rest, |cut| &rest[..cut.start()]);
    let words = pyre!(r"\.?[A-Za-z0-9]+", I).finditer(head);
    let filed = words.iter().any(|w| w.as_str().eq_ignore_ascii_case("file")) || import.is_search(rest);
    words.iter().enumerate().find_map(|(i, word)| {
        let text = word.as_str();
        let (dotted, name) = match text.strip_prefix('.') { Some(n) => (true, n.to_ascii_lowercase()), None => (false, text.to_ascii_lowercase()) };
        let beside = |nouns: &[&str]| [i.checked_sub(1), Some(i + 1)].into_iter().flatten()
            .any(|j| words.get(j).is_some_and(|w| nouns.iter().any(|n| w.as_str().eq_ignore_ascii_case(n))));
        if let Some((_, kind, itself)) = DESCRIBED.iter().find(|(k, _, _)| *k == name).filter(|_| !dotted) {
            return ((*itself || filed) && !interface.is_search(head) && !technology.is_search(&intent)).then_some(*kind);
        }
        let (_, kind) = KINDS.iter().find(|(k, _)| *k == name)?;
        let counts = dotted || beside(&["file"])
            || (NAMES.contains(&name.as_str()) && beside(&FILE_NOUNS))
            || (!PLAIN.contains(&name.as_str()) && !NAMES.contains(&name.as_str()));
        (counts && !interface.is_search(&head[word.end()..])).then_some(*kind)
    })
}

/// [`asks_for_media_file`] or [`asks_for_data_file`]: a file the person wants back that a short script
/// writes and runs once; the project job by rule, and its file handed to the chat.
pub fn asks_for_program_made_file(request: &str) -> bool {
    asks_for_media_file(request) || asks_for_data_file(request)
}

/// Visual behavior to preserve independently of the chosen implementation.
fn visual_without_technology(request: &str, route: &Value) -> bool {
    // A file of a named kind is that file, whatever it draws or plots (live test 2026-11-30, item 32).
    if asks_for_program_made_file(request) || named_text_kind(request).is_some() {
        return false;
    }
    let intent = selection_str(request);
    if requested_cli(&intent).is_some() || !named_runtimes(&intent).is_empty() || unsupported().is_search(&intent) {
        return false;
    }
    let native = pyre!(concat!(
        r"\b(?:finestra|window|nativ[ao]|native|desktop|scrivania|macos|mac\s*os|app\s+(?:per|for)\s+(?:il\s+)?mac|menu\s*bar|",
        r"barra\s+dei\s+menu|terminale|terminal|riga\s+di\s+comando|command[\s-]*line|cli|html)\b"), I);
    if native.is_search(&intent) {
        return false;
    }
    let works_on_data = pyre!(concat!(
        r"\b(?:file|files|cartell\w*|folders?|director\w*|csv|json|pdf|xlsx|foto|photos?|immagin\w*|images?|backup|",
        r"stdin|stdout|logs?|database|sqlite|script|server|api|backend|librer\w*|library|bot)\b"), I);
    let visual = pyre!(concat!(
        r"\b(?:gioc\w*|videogioc\w*|games?|animazion\w*|animat\w*|visualizzazion\w*|visuali[sz]\w*|simulazion\w*|simulator\w*|",
        r"simul\w*|grafic[oi]\s+interattiv\w*|interattiv\w*|interactive|quiz)\b"), I);
    // Drawing or plotting is visual unless it is drawn from data files (a chart of a CSV is a script's work).
    let drawn = pyre!(r"\b(?:disegn\w*|draw\w*|plot\w*)\b", I);
    let interface = pyre!(concat!(
        // What is made is an interface by its nature...
        r"\b(?:app|apps|applicazion\w*|webapp|pagin[ae]|page|pages|sit[oi]|website|web\s*site|dashboard|widget|interfacci\w*|",
        r"timer|cronometr\w*|stopwatch|countdown|conto\s+alla\s+rovescia|calcolatric\w*|calculator|tracker|flashcards?|",
        r"player|editor|selettore|picker|piano|pianoforte|portfolio|landing|",
        // ...or it is clicked, typed into, drawn on, played or charted.
        r"clic\w*|click\w*|mouse|tastiera|keyboard|grafici|charts?|bottone|bottoni|buttons?|suon\w*|sounds?|",
        r"sketch\w*|spunt\w*|tick\s+off|battitura|typing|arrow\s+keys?|frecce|tasti\s+freccia|score|punteggio)\b"), I);
    if (get(route, "source").is_null() && truthy(get(route, "graphical"))) || visual.is_search(&intent) {
        return true;
    }
    (interface.is_search(&intent) || drawn.is_search(&intent)) && !works_on_data.is_search(&intent)
}

/// `_default_runtime`: the runtime of a project whose language nobody named, or None when someone
/// named one.
///
/// People rarely say "in Python" for a small converter (S4, 2026-10-28: such a request was refused
/// with the input help). A program with a window gets Rust, because the host's macOS kit is Rust;
/// anything else gets Python. Two languages, an unsupported one, or a frontend/backend role
/// keep their own outcome.
fn default_runtime(request: &str, role: &Value, route: &Value) -> Option<&'static str> {
    if py::str_in(get(route, "runtime"), &["rust", "python", "node", "shell"]) || role.as_str() != Some("development") {
        return None;
    }
    let intent = selection_str(request);
    if requested_cli(&intent).is_some() || !named_runtimes(&intent).is_empty() || unsupported().is_search(&intent) {
        return None;
    }
    Some(if truthy(get(route, "graphical")) { "rust" } else { "python" })
}

/// A service name can be input data for a filter. Keep the ordinary backend
/// interpretation unless the request explicitly describes both streams and a field.
fn backend_requested(intent: &str) -> bool {
    if pyre!(r"\b(?:backend|back[ -]end|api|server)\b", I).is_search(intent) {
        return true;
    }
    if !pyre!(r"\b(?:servizio|service)\b", I).is_search(intent) {
        return false;
    }
    let input = pyre!(r"\b(?:stdin|standard input|input standard)\b", I);
    let output = pyre!(r"\b(?:stdout|standard output|output standard)\b", I);
    if !input.is_search(intent) || !output.is_search(intent) {
        return true;
    }
    let service_target = pyre!(concat!(
        r"\b(?:un|il|a|the)\s+(?:(?:python|node(?:\.js)?|rust|web|background|network)\s+)?(?:servizio|service)\b(?!\s+(?:field|column|key)\b)|",
        r"\b(?:https?|endpoint|daemon|demone|listen(?:s|ing)?|in ascolto)\b"), I);
    let field = pyre!(concat!(
        r"\b(?:campo|chiave|colonna|field|key|column)\s+(?:(?:named|called|chiamat[oa])\s+)?(?:service|servizio)\b|",
        r"\b(?:service|servizio)\s+(?:field|column|key)\b|",
        r"\b(?:con|with|fields?|camp[oi])\s+(?:service|servizio)\s*[(,:]"), I);
    service_target.is_search(intent) || !field.is_search(intent)
}

/// The compact static formats that the job can check and hand over individually.
fn static_extension(path: &str) -> Option<&'static str> {
    let (_, ext) = path.rsplit_once('.')?;
    if ext.eq_ignore_ascii_case("htm") {
        return Some("html");
    }
    ["html", "csv", "json", "txt", "md"].into_iter().find(|kind| ext.eq_ignore_ascii_case(kind))
}

/// An explicit final filename in a creation or delivery clause. This is intentionally
/// conservative: workspace discovery and the actor still handle ambiguous descriptions.
pub fn named_static_output(request: &str) -> Option<String> {
    if !request.contains('.') || last_follow(request).is_some() {
        return None;
    }
    // A quoted filename in prose is still a filename. Preserve just those tokens when
    // normalizing; quoted sentences, literal source, examples and code are data.
    let data = pyre!(r"<!doctype\s+html\b|<html\b|\b(?:example|esempio|sample input|input data|dati di esempio|source|sorgente)\s*:", I);
    let prose = data.search(request).map_or(request, |m| &request[..m.start()]);
    let prose = prose.replace(['“', '”', '«', '»'], "\"");
    let unquoted = pyre!(r#"(['"`])([\w-]+(?:[./][\w-]+)*\.[\w-]+)\1"#).sub(r"\2", &prose, 0);
    let text = normalize_developer_intent(&py::s(&unquoted));
    let program = pyre!(concat!(
        r"\b(?:create|make|build|write|generate|crea|realizza|scrivi)\s+(?:(?:me|a|an|the|un|una|small|simple|nuovo|piccolo)\s+)*(?:script|program|programma|cli|tool|converter|parser|server|backend)\b|",
        r"\b(?:app|application|website|editor|sito|applicazione)\s+(?:that|which|che)\s+(?:exports?|saves?|writes?|generates?|esport\w*|gener\w*|salv\w*)\b"
    ), I);
    let additional = pyre!(r"\b(?:also|additionally)\s+(?:deliver|give me|provide)(?:\s+me)?\s+(?:an?|another|a separate)\b|\b(?:inoltre|anche)\s+(?:consegna(?:mi)?|dammi)\s+un", I);
    let project = pyre!(r"\b(?:(?:whole|entire|full)\s+project|all\s+(?:the\s+)?(?:sources|source files)|(?:intero|tutto il)\s+progetto)\b", I);
    if executable_target(&text) || program.is_search(&text) || additional.is_search(&text) || project.is_search(&text) {
        return None;
    }

    // Match immediately before a path. A bare "named" or the fact that a request
    // mentions an extension does not determine whether it names an input or an output.
    // Creation, handover and download use the same description of the output file.
    // An explicit singular handover can put the filename directly after the
    // modifiers. Leave creation and download clauses as strict as before.
    const MODIFIERS: &str = r"(?:(?:single|self[- ]contained|stand[- ]?alone|downloadable|offline|unic[oa]|singol[oa]|sol[oa]|autonom[oa]|autosufficiente)\s+)*";
    const FILE_NOUN: &str = concat!(
        r"(?:(?:html|json|csv|text|txt|md|markdown)\s+)?(?:file|page|pagina)",
        r"(?:\s+(?:html|json|csv|txt|md|markdown|autonom[oa]|autosufficiente|scaricabile|offline))*\s+",
        r"(?:(?:named|called|chiamat[oa]|denominat[oa])\s+)?"
    );
    // A delivery instruction may start a sentence or be coordinated with the task.
    // Parse the recipient's action independently of the object between it and "as".
    // This lets the filename determine the deliverable even in a Python or Node workspace.
    const SINGLE: &str = r"(?:a single|one|un(?:a)?\s+(?:unic[oa]|singol[oa]|sol[oa]))";
    let clause = pyre!(&format!(concat!(
        r"(?:^|[.!?;]\s+)(?:(?:please|per favore)\s+)?",
        r"(?:create|make|build|write|prepare|generate|crea(?:mi)?|realizza(?:mi)?|scrivi(?:mi)?|prepara(?:mi)?|genera(?:mi)?)\s+",
        r"(?:(?:(?:a|an|one|un|una)\s+)?{modifiers}{file})?$",
        r"|(?:^|[.!?;]\s+|(?P<coordinated>\b(?:and|e)\s+))(?:(?:please|per favore)\s+)?",
        r"(?:deliver|return|give me|send me|consegna(?:mi)?|dammi|inviami)\s+",
        r"(?:(?P<object>it|(?:the|la|il|lo)\s+[^\W\d_]+(?:\s+[^\W\d_]+)?)\s+(?:as|come)\s+)?{single}\s+{modifiers}(?:{file})?$",
        r"|\b(?:download(?:able)?\s+as|scaric(?:are|abile)\s+come)\s+{single}\s+{modifiers}{file}$",
        r"|(?:^|[.!?;]\s+)(?:save\s+(?:it\s+)?as|salva(?:lo|la)?\s+come)\s+$"
    ), modifiers = MODIFIERS, file = FILE_NOUN, single = SINGLE), I);
    let create = pyre!(r"(?:^|[.!?;]\s+)(?:(?:please|per favore)\s+)?(?:create|make|build|write|prepare|generate|crea(?:mi)?|realizza(?:mi)?|scrivi(?:mi)?|prepara(?:mi)?|genera(?:mi)?)\b", I);
    let input = pyre!(concat!(
        r"\b(?:from|using|read|load|open|import|on|da|dal|leggi|carica|importa)\s+(?:(?:the|il|a|un|single|input|source|file|named|called|chiamato)\s+)*$|",
        r"\b(?:using|with)\s+(?:the\s+)?bundled\s+$"
    ), I);
    let mut output = None;
    let mut previous_end = 0;
    let creating = create.is_search(&text);
    for file in pyre!(r"[\w-]+(?:[./][\w-]+)*\.[a-z][\w-]*", I).finditer(&text) {
        let before = &text[previous_end..file.start()];
        previous_end = file.end();
        let path = file.as_str();
        if let Some(destination) = clause.search(before) {
            if let Some(object) = destination.name("object") {
                if pyre!(r"\b(?:existing|input|source|original|esistente|sorgente|originale)\b", I).is_search(object)
                    || (pyre!(r"\b(?:page|pagina)\b", I).is_search(object) && static_extension(path) != Some("html")) {
                    return None;
                }
            }
            if destination.name("coordinated").is_some() {
                let lead = before[..destination.start()].rsplit(['.', '!', '?', ';']).next().unwrap_or("");
                // A relative or purpose clause can assign this action to a program.
                if pyre!(r"\b(?:that|which|must|should|can|will|to|che|deve|per)\b", I).is_search(lead) {
                    return None;
                }
            }
            if text[file.end()..].starts_with(['/', '\\', '#', '=']) {
                return None;
            }
            let other_deliverable = pyre!(concat!(
                r"^[,;]?\s+(?:and|or|plus|e|o|oppure)\s+(?:(?:also|a|an|un|una|anche|separate|separato|another|second|secondo|equivalent)\s+)*",
                r"(?:file|page|pagina|document|documento|image|immagine|chart|report|zip|pdf|mp[34]|wav|png|html|csv|json|markdown|readme)\b"
            ), I);
            if other_deliverable.is_search(&text[file.end()..]) || static_extension(path).is_none() || output.is_some_and(|prior| prior != path) {
                return None;
            }
            // An output-adjunct needs something to create. A request to find or send
            // an existing download can also contain "download as".
            if !creating && pyre!(r"^[.!?;\s]*(?:download|scaric|save|salva)\w*", I).is_search(destination.as_str()) {
                return None;
            }
            output = Some(path);
        } else if !input.is_search(before) {
            // Another named file with no explicit input role might be another
            // deliverable or an alternative. Keep the whole project in that case.
            return None;
        }
    }
    output.map(str::to_owned)
}

/// A source file may be the requested attachment even though its job uses a compiler or
/// interpreter. Bind the created object to the singular handoff; keep the project if either
/// its filename or its role is ambiguous. A bound source extension can identify its runtime.
pub fn named_source_handoff(request: &str) -> Option<String> {
    named_source_declaration(request).map(|(path, _)| path)
}

fn named_source_declaration(request: &str) -> Option<(String, Option<&'static str>)> {
    let current = after_follow(request);
    if !current.contains('.') {
        return None;
    }
    let text = named_delivery_intent(current);
    // The last turn can explicitly name the sole attachment in a mixed project.
    // The attachment's format does not by itself choose the implementation language.
    let exclusive = pyre!(concat!(
        r"(?:^|[.!?;]\s+)(?:the only (?:download|attachment|file) i (?:want|need)(?: for this (?:request|task))? is",
        r"|l['’]unic[oa] (?:allegato|file|download) che (?:voglio|mi serve) è)\s+",
        r"(?P<path>[\w-]+(?:[./][\w-]+)*\.[a-z][\w-]*)[.!]?\s*$"
    ), I).search(&text);
    if let Some(handoff) = exclusive {
        let path = handoff.name("path")?;
        let declaration = pyre!(concat!(
            r"\b(?P<language>[\w+#-]+)\s+(?:(?:command[- ]line|cli)\s+)?(?:script|utility|program|tool|helper|cli)",
            r"\s+(?:named|called|chiamat[oa]|denominat[oa])\s+(?P<path>[\w-]+(?:[./][\w-]+)*\.[a-z][\w-]*)"
        ), I);
        let runtime = declaration.finditer(&text[..handoff.start()]).into_iter()
            .find(|m| m.name("path") == Some(path))
            .and_then(|m| requested_language(m.name("language")?, true));
        return Some((path.to_owned(), runtime));
    }
    if current != request {
        return None;
    }
    let handoff = pyre!(concat!(
        r"(?:^|[.!?;]\s+)(?:please\s+|per favore\s+)?(?:deliver|return|give me|send me|attach|consegna(?:mi)?|dammi|inviami|allega(?:mi)?|i (?:only|just) (?:need|want)|mi serve solo)\s+",
        r"(?:(?:only|just|solo)\s+)?(?:(?:the|that|this|il|lo|la|quel|quello)\s+)?(?:(?:resulting|resultant|risultante)\s+)?",
        r"(?P<object>[\w.+#/-]+(?:\s+[\w.+#/-]+)?)(?:\s+(?:as a download|come (?:download|allegato)))?\s*[.!]?\s*$"
    ), I).search(&text);
    let creation = handoff.as_ref().map_or(text.as_str(), |m| &text[..m.start()]);
    let creation = implementation_clause(creation);
    let named = pyre!(&format!(concat!(
        r"(?:^|[,;.!?]\s+)(?:(?:please|per favore)\s+)?(?:{action}|(?:this|the|our|my)\s+(?:[\w.+#-]+\s+)?(?:project|game|app|dashboard|program|tool)\s+(?:also\s+)?(?:needs|requires))\s+",
        r"(?P<qualifiers>(?:(?:a|an|one|un|una|uno|single|standalone|small|simple|singolo|unico)\s+)*)",
        r"(?P<object>(?:[\w.+#-]+\s+)?(?:command[- ]line\s+)?(?P<noun>program|script|tool|helper|file|programma|utility|cli)(?:\s+(?:in\s+)?[\w.+#-]+)?)\s+",
        r"(?:named|called|chiamat[oa]|denominat[oa])\s+(?P<path>[\w-]+(?:[./][\w-]+)*\.[a-z][\w-]*)(?=[\s,;.!?]|$)"
    ), action = CLI_ACTION), I).search(creation)?;
    let path = named.name("path")?;
    let explicit_single = named.name("qualifiers").is_some_and(|q| q.split_whitespace().any(|w|
        ["single", "standalone", "one", "singolo", "unico"].iter().any(|word| w.eq_ignore_ascii_case(word))));
    let object = handoff.as_ref().and_then(|m| m.name("object")).map(|v| v.trim_end_matches(['.', '!']));
    if object.is_none() {
        // A singular source describes what to create. An unbound or negated
        // delivery instruction is not permission to attach it on its own.
        let delivery = pyre!(concat!(
            r"\b(?:deliver|return|give me|send me|attach|allega(?:mi)?|consegna(?:mi)?|dammi|inviami)\b",
            r"|\bnon\s+(?:alleg|consegn|invi|mand)\w*\b"
        ), I);
        if !explicit_single || delivery.is_search(creation) { return None; }
    }
    if let Some(object) = object.filter(|v| *v != path) {
        // A single declared program can be referred to as a script, tool or utility.
        // Match a language qualifier separately so a request for a different object
        // does not silently select the first filename in the turn.
        let declared_program = !named.name("noun")?.eq_ignore_ascii_case("file")
            || std::path::Path::new(path).extension().and_then(|e| e.to_str()).and_then(source_runtime).is_some();
        let refers_to_output = |word: &str| word.eq_ignore_ascii_case("file") || (declared_program
            && ["script", "tool", "helper", "utility", "cli", "program", "programma"].iter().any(|noun| word.eq_ignore_ascii_case(noun)));
        let words: Vec<_> = object.split_whitespace().collect();
        let language = match words.as_slice() {
            [noun] if refers_to_output(noun) => None,
            [lang, noun] if refers_to_output(noun) => Some(*lang),
            [noun, lang] if refers_to_output(noun) => Some(*lang),
            _ => return None,
        };
        if language.is_some_and(|lang| !named.name("object").unwrap_or_default().split_whitespace().any(|w| w.eq_ignore_ascii_case(lang))) {
            return None;
        }
    }
    // A second name can be an input if its role is explicit, never guess which of two
    // requested sources (or an accompanying manifest) should be silently omitted.
    let input = pyre!(r"\b(?:reads?|from|using|load(?:s)?|legge|leggi|da|dal)\s+(?:(?:the|file|input|il)\s+)*$", I);
    let paths = pyre!(r"[\w-]+(?:[./][\w-]+)*\.[a-z][\w-]*", I);
    if paths.finditer(creation).into_iter().any(|m| {
        let in_declaration = m.start() >= named.start() && m.end() <= named.end();
        !in_declaration && m.as_str() != path && !input.is_search(&creation[..m.start()])
    }) {
        return None;
    }
    if pyre!(r"\b(?:(?:whole|entire|full|complete)\s+project|progetto\s+completo|intero\s+progetto|(?:also|and|with|e|con)\s+(?:(?:an?|the|its|a|il|i|un|una)\s+)?(?:manifest|readme|tests?|fixtures?|documentation)\b)", I).is_search(creation) {
        return None;
    }
    // A data file can be the attachment while any language generates it. Only a source
    // extension or an explicitly named program constrains the implementation.
    let ext = std::path::Path::new(path).extension()?.to_str()?;
    let program = !named.name("noun")?.eq_ignore_ascii_case("file");
    let runtime = source_runtime(ext).or(program.then_some("generic"));
    Some((path.to_owned(), runtime))
}

pub fn named_single_html_output(request: &str) -> Option<String> {
    // The chat router uses this as evidence that the person wants new work.
    // Once a job exists, its delivery clause alone can name the output.
    let creating = pyre!(r"^\s*(?:(?:please|per favore)\s+)?(?:create|make|build|write|prepare|generate|crea(?:mi)?|realizza(?:mi)?|scrivi(?:mi)?|prepara(?:mi)?|genera(?:mi)?)\b", I);
    if !creating.is_search(request) {
        return None;
    }
    named_static_output(request).filter(|path| static_extension(path) == Some("html"))
}

fn executable_target(text: &str) -> bool {
    let executable = pyre!(concat!(
        r"\b(?:script|program(?:ma)?|utility|cli|tool|convertitore|converter|generatore|generator|parser|backend|server)\s+",
        r"(?:in|che|that|which|per|to|for|python|rust|node|genera\w*|reads?|writes?)\b|",
        r"\b(?:python|node(?:\.js)?|rust)\s+(?:script|program|tool|cli|server|project|package|app)\b|",
        // A project in a language, or something used from the command line, is a program.
        r"\b(?:progett\w*|pacchett\w*|project|package|applicazion\w*|app)\s+(?:in\s+)?(?:python|node(?:\.js)?|rust|cargo|npm)\b|",
        r"\b(?:riga\s+di\s+comando|command[\s-]*line|terminale|terminal)\b|",
        r"\b(?:with|using|and|con|e)\s+(?:(?:a|an|un|uno|il|una)\s+)?",
        r"(?:python|node(?:\.js)?|rust|backend|server|react|vue|svelte)\b"), I);
    executable.is_search(text)
}

/// The explicit deliverable used for workspace selection, behavioural checks and delivery.
pub fn static_file_format(request: &str) -> Option<&'static str> {
    let text = normalize_developer_intent(&py::s(request));
    // A project keeps its original format on a follow-up; only an explicit current
    // destination can identify a new single-file handover.
    let original = before_follow(request);
    if original != request && executable_target(&text) {
        return None;
    }
    if let Some(path) = named_static_output(original) {
        return static_extension(&path);
    }
    if executable_target(&text) || source_project_request(after_follow(request)) {
        return None;
    }
    // The type of the requested artifact is independent of the verb or its conjugation.
    let artifact = pyre!(concat!(
        r"\b(?:pagina\s+(?:web|html|statica|offline)|(?:static|web|html)\s+page|webpage|single[- ]page\s+html|single\s+offline\s+page|",
        r"file\s+(?:statico\s+)?(?:html|json|csv|txt|md|markdown)|(?:html|json|csv|txt|markdown)\s+file)\b"), I);
    for target in artifact.finditer(&text) {
        let before = &text[..target.start()];
        let after = &text[target.end()..];
        if pyre!(r"\b(?:from|read|load|parse|import|dal|da|leggi|carica|importa)\s+(?:(?:a|an|the|un|uno|il|single|singolo)\s+)*$", I).is_search(before)
            || pyre!(r"^\s+(?:as\s+(?:an?\s+)?input|come\s+(?:dati?\s+di\s+)?input|in\s+ingresso)\b", I).is_search(after)
        {
            continue;
        }
        let label = target.as_str().to_ascii_lowercase();
        if label.contains("page") || label.contains("pagina") || label.contains("html") {
            return Some("html");
        }
        if label.contains("markdown") || label.contains("md") {
            return Some("md");
        }
        return ["json", "csv", "txt"].into_iter().find(|format| label.contains(format));
    }
    None
}

/// `_contract`: the developer contract a request selects by keywords.
pub fn contract(request: &str) -> Value {
    typed_contract(request).into_value()
}

pub fn typed_contract(request: &str) -> Contract {
    let intent = selection_str(request);
    // A picture or a file only a program makes «for my website» is that file, not a site (live test 2026-11-30, item 27).
    let front = !asks_for_program_made_file(request) && pyre!(r"\b(?:frontend|front[ -]end|sito|website|interfaccia)\b", I).is_search(&intent);
    let back = backend_requested(&intent);
    let role = if front && !back {
        "frontend"
    } else if back && !front {
        "backend"
    } else {
        "development"
    };
    let selection = cli_selection(&intent);
    let conflicting = selection.is_err();
    let explicit_cli = selection.ok().flatten();
    let runtimes = named_runtimes(implementation_clause(&intent));
    let format = static_file_format(request);
    let web_page = format == Some("html");
    let runtime: Option<&str> = if conflicting {
        None
    } else if let Some(runtime) = explicit_cli {
        Some(runtime)
    } else if runtimes.len() == 1 {
        Some(runtimes[0])
    } else if !runtimes.is_empty() {
        None
    } else if role == "frontend" {
        Some("node")
    } else if role == "backend" || web_page {
        Some("python")
    } else {
        None
    };
    let graphical = runtime == Some("rust") && rust_visible().is_search(&intent) && !rust_cli().is_search(&intent);
    let needs_build = build().is_search(&intent)
        || graphical
        || (runtime == Some("rust") && pyre!(r"\b(?:giocabile|playable)\b", I).is_search(&intent));
    let mut result = Map::new();
    Field::SkillId.insert(&mut result, py::s(DEVELOPER_ID));
    Field::SkillVersion.insert(&mut result, py::s(DEVELOPER_VERSION));
    Field::Request.insert(&mut result, py::s(request));
    Field::RequestSha256.insert(&mut result, py::s(&sha256_hex(request.as_bytes())));
    Field::Role.insert(&mut result, py::s(role));
    Field::Runtime.insert(&mut result, runtime.map(py::s).unwrap_or(Value::Null));
    Field::ProjectSlug.insert(&mut result, Value::Null);
    if let Some(format) = format {
        Field::StaticFormat.insert(&mut result, py::s(format));
    }
    Field::NeedsBuild.insert(&mut result, Value::Bool(!web_page && needs_build));
    Field::NeedsLaunch.insert(&mut result, Value::Bool(!web_page && (launch().is_search(&intent) || graphical)));
    Field::ExportDesktop.insert(&mut result, Value::Bool(desktop().is_search(&intent)));
    let request_value = py::s(request);
    Field::NeedsMigration.insert(&mut result, Value::Bool(migration_requested(&request_value)));
    Field::SourceReadonly.insert(&mut result, Value::Bool(source_verification_requested(&request_value)));
    let continues = last_follow(request).is_some();
    Field::RunOnly.insert(&mut result, Value::Bool(last_request(request).is_some_and(|r| run_only_in(r, continues) || inspection_requested(r))));
    Field::LimitS.insert(&mut result, json!(DEVELOPER_LIMIT_S));
    Field::Prerequisites.insert(&mut result, prerequisites(runtime));
    let names: Vec<String> = pyre!(r#"\b(?:progetto|project)\s+(?:chiamato|denominato|named)\s+("[^"\n]*"|“[^”\n]*”|\S+)"#, I)
        .findall(request)
        .iter()
        .map(|n| pycompat::text::rstrip_chars(strip_chars(n.one(), "\"“”"), ".,;:").to_string())
        .collect();
    // The id "Copia nome per la chat" copies (an Arc project, `progetto-` and 12 hex digits)
    // names that project too: S4 row 23 pasted it and got a new project (2026-10-29).
    let names = if names.is_empty() {
        project_id().findall(request).iter().map(|n| n.one().to_string()).collect()
    } else {
        names
    };
    if !names.is_empty() {
        let first = &names[0];
        if names.iter().all(|n| n == first) && slug().is_fullmatch(first) {
            Field::ProjectSlug.insert(&mut result, py::s(first));
        } else {
            set_invalid(&mut result);
        }
    }
    if (explicit_cli.is_none() && (runtimes.len() > 1 || unsupported().is_search(&intent)))
        || runtime.is_none()
    {
        set_invalid(&mut result);
    } else if places_project_in_person_folder(request) {
        // As the routed request: a folder the job only reads or tests on is not refused (rc.18 walk).
        set_person_folder_invalid(&mut result);
    }
    // A read-only job answers the person's last message; the earlier change requests stay in the
    // chat (live final27t, 2026-11-03: «aggiungi --decimali…» was part of a question's request).
    if result.get(Field::RunOnly.name()) == Some(&Value::Bool(true)) {
        if let Some(last) = last_request(request).filter(|last| *last != request) {
            Field::Request.insert(&mut result, py::s(last));
            Field::RequestSha256.insert(&mut result, py::s(&sha256_hex(last.as_bytes())));
        }
    }
    Value::Object(result).into()
}

/// The route memo: routes decided by chat_agent for message texts seen by this process, so a
/// follow-up can recognise its model-routed ancestor. Bounded, newest last.
#[derive(Debug, Clone, Default)]
pub struct Routes {
    map: Map<String, Value>,
}

pub const ROUTES_MAX: usize = 256;
// Project routes also survive a restart of the app: chat_agent saves kept_routes() to a private
// file and gives them back through restore_routes(). Only text hashes and decisions are kept.
const KEPT_FIELDS: [&str; 6] = ["route", "runtime", "graphical", "desktop", "source", "text_sha256"];

fn kept(route: &Value) -> Value {
    let mut out = Map::new();
    for field in KEPT_FIELDS {
        if let Some(v) = route.as_object().and_then(|o| o.get(field)) {
            out.insert(field.to_string(), v.clone());
        }
    }
    Value::Object(out)
}

impl Routes {
    pub fn new() -> Self {
        Self::default()
    }

    /// From the Python `_ROUTES` dict (bridge) or a saved file.
    pub fn from_value(v: &Value) -> Self {
        Routes { map: v.as_object().cloned().unwrap_or_default() }
    }

    pub fn to_value(&self) -> Value {
        Value::Object(self.map.clone())
    }

    pub fn get(&self, key: &str) -> Option<&Value> {
        self.map.get(key)
    }

    pub fn remember(&mut self, text: &str, route: Value) {
        let key = sha256_hex(text.as_bytes());
        self.map.shift_remove(&key);
        self.map.insert(key, route);
        while self.map.len() > ROUTES_MAX {
            let first = self.map.keys().next().cloned().unwrap();
            self.map.shift_remove(&first);
        }
    }

    pub fn kept(&self) -> Value {
        let mut out = Map::new();
        for (key, route) in &self.map {
            if route.is_object()
                && get(route, "route").as_str() == Some("develop")
                && !truthy(get(route, "clarifies"))
                && get(route, "source").as_str() != Some("clarification")
            {
                out.insert(key.clone(), kept(route));
            }
        }
        Value::Object(out)
    }

    pub fn restore(&mut self, saved: &Value) {
        if let Some(saved) = saved.as_object() {
            for (key, route) in saved {
                if pyre!(r"[0-9a-f]{64}").is_fullmatch(key) && route.is_object() && get(route, "route").as_str() == Some("develop")
                    && !self.map.contains_key(key)
                {
                    self.map.insert(key.clone(), kept(route));
                }
            }
        }
    }

    pub fn clear(&mut self) {
        self.map.clear();
    }
}

/// Where a route came from: the body's own host-set route, or the memo.
#[derive(Debug, Clone)]
pub struct Route {
    pub value: Value,
    pub from_body: bool,
}

/// The router's decision for this body's current message, or None (use keywords).
pub fn route_of(body: &Value, text: Option<&str>, routes: &Routes) -> Option<Route> {
    let owned;
    let text = match text {
        Some(t) => t,
        None => {
            owned = current(body);
            &owned
        }
    };
    let key = sha256_hex(text.as_bytes());
    let route = get(body, "earendel_route");
    if route.is_object()
        && get(route, "text_sha256").as_str() == Some(key.as_str())
        && py::str_in(get(route, "route"), &["develop", "file", "chat", "command"])
    {
        return Some(Route { value: route.clone(), from_body: true });
    }
    let remembered = routes.get(&key)?;
    // A clarification carries another turn's original request: valid only in its own body.
    if truthy(remembered) && (truthy(get(remembered, "clarifies")) || get(remembered, "source").as_str() == Some("clarification")) {
        return None;
    }
    Some(Route { value: remembered.clone(), from_body: false })
}

/// The original request a host clarification route continues, or None.
///
/// Only the host-set route in this very body counts (task_loop strips any client copy), with
/// source 'clarification', for a user message whose parent is the receipt's assistant message.
pub fn clarifies(body: &Value, route: &Route) -> Option<String> {
    if !body.is_object() || !route.from_body || get(&route.value, "source").as_str() != Some("clarification") {
        return None;
    }
    let direct = get(body, "user_message");
    let parent = if direct.is_object() { get(direct, "parentId") } else { &py::NULL };
    let text = get(&route.value, "clarifies").as_str()?;
    if pycompat::text::strip(text).is_empty() || !truthy(parent) || get(&route.value, "parent_id") != parent {
        return None;
    }
    Some(text.to_string())
}

/// A contract for a model-routed request: keyword rules no longer decide selection.
///
/// The model supplies runtime, graphical and Desktop; explicit formats (project
/// name, SQLite migration, read-only verification) keep their exact parsers.
pub fn routed_contract(request: &str, route: &Value) -> Value {
    let mut result = match contract(request) {
        Value::Object(o) => o,
        _ => unreachable!(),
    };
    if let Some(delivery @ ("auto" | "project_zip")) = get(route, "delivery").as_str() {
        Field::Delivery.insert(&mut result, py::s(delivery));
    }
    let runtime = get(route, "runtime").as_str().filter(|r| known_runtime(r));
    // A single named implementation takes precedence over a routing guess.
    let intent = selection_str(request);
    let Ok(explicit_cli) = cli_selection(&intent) else { return Value::Object(result) };
    let named = named_runtimes(implementation_clause(&intent));
    let runtime = if let Some(explicit) = explicit_cli {
        Some(explicit)
    } else if named.len() == 1 {
        Some(named[0])
    } else {
        runtime
    };
    let first = before_follow(request);
    let named_nothing = explicit_cli.is_none() && named.is_empty() && !unsupported().is_search(&intent);
    let visual = named_nothing && visual_without_technology(first, route);
    // A concrete legacy route without an origin retains the visual recipe used when it was saved.
    let legacy_visual = visual && get(route, "source").is_null() && runtime.is_some_and(|r| r != "generic");
    let browser = pyre!(concat!(r"\b(?:browser[- ](?:game|app|page)|",
        r"(?:(?:in|for)\s+(?:(?:the|a|an|my|your|any)\s+)?|(?:nel|per il|in un)\s+)browser",
        r"(?![- ](?:histor(?:y|ies)|bookmarks?|profiles?|caches?|storage|cookies?|logs?|extensions?|settings|tabs?|windows?)\b)|",
        r"(?:make|build|create|design|want|need|fammi|crea(?:mi)?|realizza(?:mi)?|prepara(?:mi)?|vorrei)\s+(?:me\s+)?(?:(?:a|an|un|una)\s+)?",
        r"(?:(?:small|simple|piccolo|semplice)\s+)?(?:website|web\s+site|landing\s+page|sito(?:\s+web)?|pagina\s+di\s+presentazione))\b"), I)
        .is_search(&selection_str(first)) && !asks_for_program_made_file(first);
    let runtime = if named_nothing && !result.contains_key("static_format") && (legacy_visual || browser) {
        result.insert("static_format".into(), py::s("html"));
        result.insert("needs_build".into(), json!(false));
        result.insert("needs_launch".into(), json!(false));
        None
    } else {
        runtime
    };
    // A routing guess supplies no implementation constraint for a fresh project.
    // Previously stored contracts and requests for a particular deliverable retain their recipes.
    let inferred = matches!(get(route, "source").as_str(), Some("model" | "rule"));
    let implementation_open = named_nothing && !result.contains_key("static_format")
        && !asks_for_program_made_file(first) && named_text_kind(first).is_none()
        && last_follow(request).is_none()
        && (!result.get(Field::ProjectSlug.name()).is_some_and(truthy) || asks_for_new_program(implementation_clause(request)))
        && (inferred || runtime.is_none() || runtime == Some("generic"));
    if implementation_open && visual {
        result.insert("visual_interface".into(), Value::Bool(true));
    }
    let runtime = if implementation_open { Some("generic") } else { runtime };
    let web_page = result.get("static_format").and_then(Value::as_str) == Some("html");
    let runtime = if web_page {
        runtime.filter(|r| *r != "rust").or(Some("python"))
    } else {
        runtime.or_else(|| default_runtime(request, &result["role"], route))
    };
    if let Some(runtime) = runtime {
        result.insert("runtime".into(), py::s(runtime));
        result.insert("prerequisites".into(), prerequisites(Some(runtime)));
        let named = pyre!(r"\b(?:progetto|project)\s+(?:chiamato|denominato|named)\s", I).is_search(request)
            || project_id().is_search(request);
        let has_error = result.get("skill_error").map(truthy).unwrap_or(false);
        if has_error && !(named && result["project_slug"].is_null()) {
            result.shift_remove("skill_error");
            result.shift_remove("help");
        }
    }
    // The router's «graphical» is a visual interface: for a request that names a web page, app web, site or
    // browser and no native window, that interface is the page (rc.5 walk, 2026-12-06).
    let window = !web_page && ((truthy(get(route, "graphical")) && !implementation_open && !names_web_ui(&selection_str(first))) ||
        ((implementation_open || result["runtime"].as_str() == Some("python")) && requests_window_ui(&selection_str(first))));
    // A named standalone source has its own requested interface. The enclosing project can
    // keep its window even when this particular deliverable runs in the terminal.
    let window = window && {
        let current = after_follow(request);
        !(named_source_handoff(current).is_some() && requests_cli(current)
            && !mentions_native_window(&selection_str(current)))
    };
    let graphical = window && result["runtime"].as_str() == Some("rust");
    if window && !graphical {
        // Only the Rust window kit supports the host's observation check. Other runtimes
        // still keep the router's window intent for their opening and delivery.
        result.insert("window_app".into(), Value::Bool(true));
    }
    // The model's reading decides whether there is a window to watch, not keywords: "me li mostri
    // a gruppi" made a command-line duplicate finder a window app (0.2.8, 2026-10-23).
    result.insert("needs_launch".into(), Value::Bool(graphical));
    let needs_build = truthy(&result["needs_build"]) || graphical;
    result.insert("needs_build".into(), Value::Bool(needs_build));
    let export = truthy(&result["export_desktop"]) || truthy(get(route, "desktop"));
    result.insert("export_desktop".into(), Value::Bool(export));
    // The project is always made in Earendel's own workspace: a request that places it in one of the
    // person's folders is refused. A folder the program will read ("lo userei su cartelle come
    // questa: /Users/…", «provalo sulla cartella /Users/…») is not a place for the project: it stays in
    // the request the job reads at the open level, the Mac's own terminal; a fenced level leaves it out
    // ([`fence_person_folders`], called where the job's level is known).
    if result["runtime"].is_null() {
        set_invalid(&mut result);
    } else if places_project_in_person_folder(request) {
        set_person_folder_invalid(&mut result);
    }
    Value::Object(result)
}

/// A request that asks to create or save the project itself in one of the person's folders («Crea il
/// progetto nella cartella /Users/…», «Save the project in /Users/…»): a verb that makes or saves, then
/// the folder, with no word between them that makes the folder something the program reads, analyses or
/// is tried on. rc.18 walk (2026-12-09): «un programma … che legga tutti i file .log nella cartella
/// /private/…» was refused; a folder the job only reads or tests on is never a reason to refuse.
pub fn places_project_in_person_folder(request: &str) -> bool {
    let location = pyre!(concat!(
        r"\b(?:in|nella|nel|dentro|sotto|into|inside|under|within)\s+(?:(?:la|una|the|my|mia|a)\s+)?",
        r#"(?:(?:cartella|directory|folder)\s+)?["'`]?"#,
        r"(?:(?<!\w)/(?:Users|tmp|private|home|var|etc)(?:/|\b)|\b[A-Za-z]:[\\/])"), I);
    let makes = pyre!(concat!(
        r"\b(?:crea(?:mi|lo|re)?|fa(?:i|mmi|llo)|genera(?:mi|lo)?|scrivi(?:mi|lo)?|prepara(?:mi|lo)?|realizza(?:mi|lo)?|",
        r"costruisci(?:mi|lo)?|sviluppa(?:mi|lo)?|salva(?:mi|lo|re)?|metti(?:mi|lo)?|",
        r"create|make|build|write|generate|develop|save|put|place|store|set\s+up)\b"), I);
    // What the program reads, analyses or is tried on: the folder after one of these is its input.
    let reads = pyre!(concat!(
        r"\b(?:legg\w*|lett\w*|analizz\w*|elabor\w*|contare|conti|conta|esamin\w*|scansion\w*|cerc\w*|",
        r"prov\w*|test\w*|esegu\w*|lanc\w*|",
        r"read\w*|analy[sz]\w*|process\w*|count\w*|scan\w*|search\w*|look\w*|go(?:es)?\s+through|tr(?:y|ies)|tested|run\w*|",
        r"files|csvs?|tsv|logs|pdfs|immagini|foto|photos|pictures|images|documenti|documents|dati|data|",
        r"estratti|ricevute|receipts|statements)\b"), I);
    location.finditer(request).into_iter().any(|found| {
        let before = &request[..found.start()];
        // The clause the folder is in: a new sentence starts a new request.
        let clause = before.rfind(['.', '!', '?', ';', '\n']).map_or(before, |end| &before[end + 1..]);
        makes.finditer(clause).last().is_some_and(|verb| !reads.is_search(&clause[verb.end()..]))
    })
}

fn set_person_folder_invalid(result: &mut Map<String, Value>) {
    result.insert("skill_error".into(), py::s("input_invalid"));
    result.insert("help".into(), py::s(tr(PERSON_FOLDER_HELP)));
}

/// At a fenced terminal level (Protected, Ask) the job gets the request with the person's folders left
/// out, so neither the actor nor the review reaches for them (0.2.17 native round). At the open level
/// (founder 2026-11-30: the job's terminal is the Mac's own) they stay, and the job can try the program
/// on the folder the person named (rc.17 walk 2026-12-09).
pub fn fence_person_folders(contract: &mut Value) {
    let Some(request) = contract.get(Field::Request.name()).and_then(Value::as_str) else { return };
    if !host_path().is_search(request) {
        return;
    }
    let replaced = pyre!(concat!(r"(?:(?<!\w)/(?:Users|tmp|private|home|var|etc)(?:/|\b)|\b[A-Za-z]:[\\/])", r"\S*"))
        .sub(earendel_i18n::pick("una cartella della persona", "a folder of the person's"), request, 0);
    insert(contract, Field::RequestSha256.name(), py::s(&sha256_hex(replaced.as_bytes())));
    insert(contract, Field::Request.name(), py::s(&replaced));
}

fn insert(v: &mut Value, key: &str, value: Value) {
    v.as_object_mut().unwrap().insert(key.to_string(), value);
}

/// Things a person asks to be made that are delivered as files to try.
pub const MADE_THINGS: [&str; 46] = [
    "programma", "programmino", "gioco", "giochino", "videogioco", "app", "applicazione", "pagina", "sito", "tool", "strumento",
    "script", "utility", "convertitore", "calcolatrice", "calcolatore", "simulatore", "simulazione", "animazione", "visualizzazione",
    "dashboard", "bot", "gestionale", "quiz", "timer", "cronometro", "orologio", "editor", "cli", "programmi", "giochi", "applicazioni",
    "game", "page", "website", "site", "program", "application", "simulator", "simulation", "animation", "visualization", "widget",
    "webapp", "player", "generatore",
];

/// "crea un nuovo gioco": a new program, even in a chat that already has one.
///
/// «add a new level», «aggiungi un altro nemico» change the program they are in (routing corpus
/// probes, 2026-11-26): «new/another» names a new program only next to a word for one.
pub fn asks_for_new_program(current: &str) -> bool {
    // A self-contained creation request can start another project without saying "new".
    // A script explicitly requested inside this project remains part of it.
    let creation = pyre!(concat!(
        r"^(?:(?:please|per favore|ora|now|puoi|can you|could you)\s+)*(?:build|create|write|make|develop|",
        r"crea(?:mi)?|scrivi(?:mi)?|costruisci(?:mi)?|prepara(?:mi)?|fammi|realizza(?:mi)?)\s+",
        r"(?:me\s+)?(?:(?:a|an|un|una|uno)\s+|un['’])"), I);
    let request = current.trim().to_lowercase();
    let makes_artifact = creation.match_(&request).is_some_and(|prefix| {
        request[prefix.end()..].split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).take(5)
            .take_while(|w| !matches!(*w, "for" | "of" | "in" | "to" | "per" | "del" | "di" | "nel"))
            .any(|w| MADE_THINGS.contains(&w) || matches!(w, "project" | "progetto"))
    });
    let in_project = pyre!(concat!(
        r"\b(?:for it|to it|inside it)\b|\b(?:in|for|to|inside|into|within)\s+(?:the|this|my|our|existing|current)\s+(?:(?:current|existing)\s+)?(?:project|app|game|site|script|program|tool)\b|",
        r"\b(?:nel|nello|nella|per il|per la|per lo|in questo|in questa|al|alla)\s+(?:progetto|app|gioco|sito|script|programma)\b"), I);
    (makes_artifact && !in_project.is_search(current))
        || pyre!(r"\b(?:da\s+zero|from\s+scratch|ricominci\w*|start\s+over)\b", I).is_search(current)
        || pyre!(concat!(
            r"\b(?:nuov[oaie]|altr[oaie]|new|another|different|diversa|diverso)\s+(?:\w+\s+)?",
            r"(?:programm\w*|program|script|app\w*|applicazion\w*|gioc\w*|game|progett\w*|project|tool|strument\w*|pagin\w*|page|",
            r"sit[oi]|website|cli|utility|convertitor\w*|calcolatric\w*|calculator)\b|",
            r"\b(?:programm\w*|program|script|app\w*|applicazion\w*|gioc\w*|game|progett\w*|project|tool|strument\w*|pagin\w*|page|",
            r"sit[oi]|website|cli|utility|convertitor\w*|calcolatric\w*|calculator)\s+(?:\w+\s+)?(?:nuov[oaie]|divers[oa])\b"), I)
            .is_search(current)
}

/// [`asks_for_new_program`], also after a word or two that open the turn («Adesso fammi un'app…», «Ok,
/// now make a game…»): whether this request makes a program of its own rather than changing the one the
/// project delivered. Not used for routing (which keeps [`asks_for_new_program`]): what a delivery in a
/// project says of an earlier job's file (rc.18 walk 2026-12-10).
pub fn makes_new_program(request: &str) -> bool {
    let current = after_follow(request).trim();
    let mut rest = current;
    for _ in 0..3 {
        if asks_for_new_program(rest) {
            return true;
        }
        match rest.split_once(char::is_whitespace) {
            Some((_, tail)) => rest = tail.trim_start(),
            None => return false,
        }
    }
    false
}

/// A user turn after a delivery that ends the work on that project: an explicit cancellation or
/// "don't change it". A question or a command in between does not (S4 rows 24 and 25, 2026-10-29:
/// "che numero stampa adesso?" between delivery and correction made the correction a new
/// project written from scratch).
///
/// Only when the turn asks for nothing else: «lascia stare i colori, cambia solo il formato» and «non
/// toccare il codice, dimmi solo quali test falliscono» go on with the project (routing corpus,
/// 2026-11-26: the next message started a new project from scratch).
pub fn ends_project(text: &str) -> bool {
    let intent = selection_str(text);
    if cancel().is_search(&intent) {
        return true;
    }
    let stop = pyre!(concat!(r"\b(?:lascia\s+(?:perdere|stare)|forget\s+(?:about\s+)?it|never\s?mind|",
                             r"non\s+(?:\w+\s+){0,3}(?:modific\w*|tocc\w*|cambi\w*|continu\w*|proced\w*))\b"), I);
    let Some(found) = stop.search(&intent) else { return false };
    // What the turn asks besides the stop: a change, a run, a look or a question goes on with the project.
    let rest = format!("{} {}", &intent[..found.start()], &intent[found.end()..]);
    let rest = rest.trim();
    !(asks_changes(rest)
        || run_only_in(rest, true)
        || inspection_requested(rest)
        || rest.ends_with('?')
        || pyre!(r"\b(?:dimmi|tell\s+me|mostrami|show\s+me)\b", I).is_search(rest))
}

/// A development message in a chat whose previous requests built a project continues that
/// project, whatever its wording (founder, 2026-10-24: "non funziona, il totale è sbagliato" used to
/// start an empty project knowing only that sentence). Another runtime is another program.
pub fn continued_project(body: &Value, current: &str, route: &Value, routes: &Routes) -> Option<Value> {
    if asks_for_new_program(current) {
        return None;
    }
    let mut priors: Vec<(String, Value)> = Vec::new();
    for prior in branch_users(body, current).into_iter().rev() {
        if ends_project(&prior) {
            break;
        }
        match route_of(&json!({}), Some(&prior), routes) {
            Some(r) if get(&r.value, "route").as_str() == Some("develop") => {
                let start = asks_for_new_program(&prior);
                priors.push((prior, r.value));
                if start { break; }
            }
            // Only project routes are persisted. After a restart, intervening chat turns
            // have no entry, but the original project brief is still on the saved branch.
            None if asks_for_new_program(&prior) => break,
            _ => continue,
        }
    }
    let first = &priors.last()?.1;
    let first_runtime = get(first, "runtime").as_str().filter(|r| known_runtime(r));
    let runtime = match get(route, "runtime").as_str().filter(|r| known_runtime(r)) {
        Some(r) => Value::String(r.to_string()),
        None => get(first, "runtime").clone(),
    };
    if first_runtime.is_some() && runtime.as_str() != first_runtime {
        return None;
    }
    let mut merged = first.as_object().cloned().unwrap_or_default();
    merged.insert("runtime".into(), runtime);
    merged.insert("graphical".into(), Value::Bool(truthy(get(first, "graphical")) || truthy(get(route, "graphical"))));
    merged.insert("desktop".into(), Value::Bool(truthy(get(first, "desktop")) || truthy(get(route, "desktop"))));
    let mut texts: Vec<&str> = priors.iter().rev().map(|(t, _)| t.as_str()).collect();
    texts.push(current);
    let mut result = routed_contract(&texts.join(follow_label()), &Value::Object(merged));
    if truthy(get(&result, "skill_error")) {
        return None;
    }
    insert(&mut result, "continues", Value::Bool(true));
    Some(result)
}

pub fn routed_request(body: &Value, current: &str, route: &Route, routes: &Routes) -> Option<Value> {
    let is_develop = get(&route.value, "route").as_str() == Some("develop");
    let original = if is_develop { clarifies(body, route) } else { None };
    if let Some(original) = original {
        // Answers to a project's open questions (M1.8): the host's receipt supplied the original
        // request; the job continues from it plus the answers, and does not ask again.
        let mut selected = routed_contract(&format!("{original}{}{current}", clarified_label()), &route.value);
        insert(&mut selected, "clarified", Value::Bool(true));
        return Some(selected);
    }
    let mut selected = None;
    if is_develop {
        if let Some(continued) = continued_project(body, current, &route.value, routes) {
            return Some(continued);
        }
        let contract = routed_contract(current, &route.value);
        // A bare continuation ("procedi") keeps its ancestor's runtime before any default.
        let defaulted = default_runtime(current, &contract["role"], &route.value).is_some();
        if (!contract["runtime"].is_null() || !truthy(get(&contract, "skill_error")))
            && !(defaulted && follow().is_search(&selection_str(current)))
        {
            return Some(contract);
        }
        selected = Some(contract);
    }
    // A continuation ("procedi", "mettilo sul desktop") inherits its project from
    // the nearest developer ancestor, as with keyword routing.
    if follow().is_search(&selection_str(current)) {
        for prior in branch_users(body, current).into_iter().rev() {
            let prior_value = py::s(&prior);
            let mut result = if let Some(prior_route) = route_of(&json!({}), Some(&prior), routes) {
                if get(&prior_route.value, "route").as_str() != Some("develop") {
                    break;
                }
                let mut merged = prior_route.value.as_object().cloned().unwrap_or_default();
                merged.insert(
                    "desktop".into(),
                    Value::Bool(truthy(get(&prior_route.value, "desktop")) || truthy(get(&route.value, "desktop"))),
                );
                routed_contract(&format!("{prior}{}{current}", follow_label()), &Value::Object(merged))
            } else if excluded(&selection_str(&prior)) {
                break;
            } else if explicit(&prior_value) {
                contract(&format!("{prior}{}{current}", follow_label()))
            } else if follow().is_search(&selection_str(&prior)) {
                continue;
            } else {
                break;
            };
            let current_value = py::s(current);
            insert(&mut result, "needs_migration", Value::Bool(migration_requested(&current_value)));
            insert(&mut result, "source_readonly", Value::Bool(source_verification_requested(&current_value)));
            return Some(result);
        }
    }
    selected
}

/// Select one current developer request; never consult assistant authority.
///
/// When chat_agent has decided this message, its route selects; the
/// keyword rules below are the fallback for messages no model has read.
pub fn developer_request(body: &Value, use_routes: bool, routes: &Routes) -> Option<Value> {
    if !body.is_object() {
        return None;
    }
    let current = current(body);
    let intent = selection_str(&current);
    // Preserve the independently validated EAR-102 prototype entry, including
    // its malformed-input error path. Free-form frontend projects select here.
    if pyre!(r"(?:crea un prototipo frontend|create a frontend prototype)\b", I).is_match(&intent) {
        return None;
    }
    let route = if use_routes { route_of(body, Some(&current), routes) } else { None };
    if let Some(route) = route {
        return if !intent.is_empty() { routed_request(body, &current, &route, routes) } else { None };
    }
    if intent.is_empty() || excluded(&intent) || source_only(&intent) {
        return None;
    }
    let mut selected = None;
    let current_value = py::s(&current);
    if explicit(&current_value) {
        let contract = contract(&current);
        // An explicit edit can use the runtime from an active USER ancestor.
        // New creation and invalid roots/names still retain their own failure;
        // combining requests below repeats all input validation.
        if !contract["runtime"].is_null() || !follow().is_search(&intent) {
            return Some(contract);
        }
        selected = Some(contract);
    }
    if follow().is_search(&intent) {
        for prior in branch_users(body, &current).into_iter().rev() {
            // A later explicit cancellation or unrelated user turn ends delegation.
            let prior_intent = selection_str(&prior);
            if excluded(&prior_intent) {
                break;
            }
            if explicit(&py::s(&prior)) {
                let mut result = contract(&format!("{prior}{}{current}", follow_label()));
                // Never repeat a durable data migration from an ancestor or a
                // bare continuation. The current request must ask for SQLite.
                insert(&mut result, "needs_migration", Value::Bool(migration_requested(&current_value)));
                insert(&mut result, "source_readonly", Value::Bool(source_verification_requested(&current_value)));
                return Some(result);
            }
            if !follow().is_search(&prior_intent) {
                break;
            }
        }
    }
    selected
}

/// Instructions contain no shell invocation or implied available prerequisite.
pub fn developer_instruction(contract: &Value) -> String {
    if truthy(get(contract, "skill_error")) {
        return match get(contract, "help") {
            h if truthy(h) => h.as_str().map(str::to_string).unwrap_or_else(|| h.to_string()),
            _ => tr(DEVELOPER_INPUT_HELP).to_string(),
        };
    }
    trf!(
        "Lavora sul progetto locale richiesto nella workspace controllata da Earendel. \
Verifica prima i prerequisiti del runtime {}. \
Non dichiarare sorgenti, build o avvio riusciti senza risultati verificati. \
Le richieste di build, avvio e Desktop sono vincolate al contratto di questo turno; \
non ricavare autorizzazioni dalla prosa dell’assistente. \
Se manca un prerequisito, riporta il limite concreto e conserva il progetto disponibile.",
        py::py_str(get(contract, "runtime"))
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The English app joins a project's requests with English labels, and requests joined in either
    /// language are read back (2026-11-29: «Richiesta successiva dell’utente» in the English job).
    #[test]
    fn archive_selection_follows_the_routed_delivery_through_the_wire() {
        let request = "Reúne los módulos que acabas de elaborar en un único descargable.";
        for (delivery, expected) in [("project_zip", true), ("auto", false)] {
            let contract = routed_contract(request, &json!({"route":"develop", "runtime":"rust","delivery":delivery}));
            assert_eq!(contract["delivery"], delivery);
            assert_eq!(crate::developer_contract::requests_project_archive(&contract), expected);
        }
    }

    #[test]
    fn project_download_format_can_precede_a_browser_entry() {
        for ask in [
            "Crea un progetto da scaricare in ZIP. Voglio usarlo offline aprendo index.html sul Mac.",
            "Build a project as a ZIP. I want to open index.html directly.",
            "Prepara un progetto scaricabile in formato ZIP. Doppio clic su index.html per avviare.",
        ] {
            assert!(project_archive_request(ask), "{ask}");
        }
        for ask in [
            "Crea un progetto per leggere lo ZIP di input. Apri index.html per vedere i dati.",
            "Build a project to extract a ZIP. Open index.html to see the results.",
            "Crea un progetto da scaricare in ZIP con solo foto e un documento PDF.",
            "Create a project without a ZIP. Open index.html directly.",
        ] {
            assert!(!project_archive_request(ask), "{ask}");
        }
    }

    #[test]
    fn offline_browser_instructions_can_follow_the_entry_filename() {
        for ask in [
            "Vorrei uno ZIP completo con index.html da aprire offline.",
            "Make a ZIP containing index.html to open in my browser.",
        ] {
            assert!(opens_browser_entry(ask), "{ask}");
            assert!(project_archive_request(ask), "{ask}");
        }
        for ask in [
            "Read an input ZIP with index.html to open in my browser.",
            "Confronta index.html da aprire offline con il mio ZIP precedente.",
            "Vorrei uno ZIP di foto con un elenco. index.html da aprire offline è un esempio.",
        ] {
            assert!(!project_archive_request(ask), "{ask}");
        }
        assert!(!opens_browser_entry("Parse index.html to open a database."));
    }

    #[test]
    fn a_definite_archive_can_contain_new_software() {
        for ask in [
            "Mandami lo ZIP di uno script Rust per filtrare stringhe.",
            "Allega il file ZIP con una nuova utility Python per disegnare una spirale.",
            "Please attach the ZIP containing a tiny command-line tool in Node.",
            "Send me the archive ZIP of a new CLI in Rust.",
        ] {
            assert!(project_archive_request(ask), "{ask}");
        }
        for ask in [
            "Mandami di nuovo lo ZIP di uno script Python.",
            "Riallega lo ZIP di un programma Rust che hai già creato.",
            "Send me the ZIP of my existing Python program.",
            "Allega lo ZIP con il programma precedente.",
            "Apri lo ZIP di uno script Rust e spiegamelo.",
            "Leggi il file ZIP con una utility Python.",
            "Allega lo ZIP di un report PDF fatto in Python.",
            "Do not attach the ZIP with a new Python script.",
            "What is inside the ZIP of a Python project?",
        ] {
            assert!(!project_archive_request(ask), "{ask}");
        }
    }

    #[test]
    fn follow_up_labels_are_english_in_the_english_app_and_read_in_both() {
        earendel_i18n::FORCED.with(|f| f.set(Some(true)));
        let (follow, clarified) = (follow_label(), clarified_label());
        earendel_i18n::FORCED.with(|f| f.set(None));
        assert_eq!((follow, clarified), (FOLLOW_LABEL_EN, CLARIFIED_LABEL_EN));
        let mixed = format!("Crea uno script{FOLLOW_LABEL}add a flag{FOLLOW_LABEL_EN}run the tests");
        assert_eq!(after_follow(&mixed), "run the tests");
        assert_eq!(before_follow(&mixed), "Crea uno script");
        assert_eq!(last_request(&format!("a{FOLLOW_LABEL_EN}b")), Some("b"));
        assert_eq!(last_request(&format!("a{CLARIFIED_LABEL_EN}b")), None);
    }
    fn develop(runtime: Value, graphical: bool) -> Value {
        json!({"route": "develop", "runtime": runtime, "graphical": graphical, "desktop": false, "source": "model"})
    }

    fn routed(text: &str, route: Value) -> Value {
        let mut routes = Routes::new();
        routes.remember(text, route);
        developer_request(&json!({"user_message": text}), true, &routes).unwrap()
    }

    /// rc.17 walk 2026-12-09: «Provalo sulla cartella /private/tmp/…/estratti» reached the job as «Provalo
    /// sulla cartella a folder of the person's»; the job tested on samples it made and said no folder was
    /// given. At the open level (the Mac's own terminal, founder 2026-11-30) the folders stay; a fenced
    /// level still leaves them out ([`fence_person_folders`]).
    #[test]
    fn a_folder_the_person_names_stays_in_the_request_until_a_fenced_level_leaves_it_out() {
        let text = "Mi serve un programmino da terminale che legge gli estratti conto in CSV e stampa le spese per \
                    categoria, mese per mese. Provalo sulla cartella /Users/giuseppe/Documenti/Estratti conto/2026 \
                    e poi su /Volumes/M2 990 PRO/Archivio banca";
        let open = routed(text, develop(json!("python"), false));
        assert!(open.get("skill_error").is_none(), "{open}");
        assert_eq!(open["request"], json!(text), "{open}");
        assert_eq!(open["request_sha256"], json!(sha256_hex(text.as_bytes())));

        let mut fenced = open.clone();
        fence_person_folders(&mut fenced);
        let request = fenced["request"].as_str().unwrap();
        assert!(!request.contains("/Users/"), "{request}");
        assert!(request.contains("Provalo sulla cartella una cartella della persona") || request.contains("a folder of the person's"), "{request}");
        assert_eq!(fenced["request_sha256"], json!(sha256_hex(request.as_bytes())));

        // A request with no folder of the person's is the same at every level.
        let plain = routed("Fammi un programmino da terminale per le spese", develop(json!("python"), false));
        let mut fenced = plain.clone();
        fence_person_folders(&mut fenced);
        assert_eq!(fenced, plain);
    }

    #[test]
    fn cli_is_a_requested_interface_independent_of_the_runtime() {
        for request in ["Write a Perl script that prints dates.", "Crea uno script per unire due liste.",
                        "Create a program for use from the terminal.", "Una utility da riga di comando.",
                        "Could you write me a little terminal tool that prints the averages?"] {
            assert!(requests_cli(request), "{request}");
        }
        for request in ["Make a native window that can open a script.", "Make a library for processing dates.",
                        "Build a small tool for my Mac that imports a script."] {
            assert!(!requests_cli(request), "{request}");
        }
    }

    #[test]
    fn separate_command_line_source_overrides_only_its_own_interface() {
        let route = json!({"source":"model","runtime":"python","graphical":true});
        let prior = "Build a Python window app.";
        for (request, window) in [
            ("Add shortcuts to the existing window.", true),
            ("Open a terminal from the settings menu.", true),
            ("Build a Python script named panel.py. Open a native window using the command-line arguments. The only download I want is panel.py.", true),
            ("Write a standalone Perl script named sum.pl. Read the values from the terminal. The only download I want is sum.pl.", false),
        ] {
            let contract = routed_contract(&format!("{prior}{FOLLOW_LABEL_EN}{request}"), &route);
            assert_eq!(contract["window_app"] == true, window, "{request}: {contract}");
        }
    }

    #[test]
    fn new_jobs_keep_the_technology_open_across_rule_and_model_guesses() {
        for source in ["rule", "model"] {
            for guess in [Value::Null, json!("rust"), json!("python"), json!("node")] {
                let route = json!({"runtime":guess, "source":source, "graphical":false});
                let c = routed_contract("Make a little tool for my Mac that organizes saved reading lists.", &route);
                assert_eq!(c["runtime"], "generic", "{route}: {c}");
                assert_eq!(c["prerequisites"], json!([]));
                assert!(c["static_format"].is_null());
                assert_eq!(routed_contract("Build a Python tool for my Mac.", &route)["runtime"], "python");
                assert_eq!(routed_contract("Build a Rust tool for my Mac.", &route)["runtime"], "rust");
            }
        }
        let named_project = routed_contract("Create a project named almanac to organize saved recipes.", &json!({"source":"rule","runtime":"python"}));
        assert_eq!(named_project["project_slug"], "almanac");
        assert_eq!(named_project["runtime"], "generic");
        let guessed_window = routed_contract("Build a tool for my Mac to group my recipes.", &json!({"source":"model","runtime":"rust","graphical":true}));
        assert_eq!(guessed_window["runtime"], "generic");
        assert!(guessed_window["static_format"].is_null());
        assert!(!truthy(&guessed_window["window_app"]));
        let window = routed_contract("Crea una finestra nativa per confrontare due elenchi.", &json!({"source":"rule","runtime":"rust","graphical":true}));
        assert_eq!(window["runtime"], "generic");
        assert_eq!(window["window_app"], true);
        let pinned = routed_contract("Build a tool for my Mac.", &json!({"runtime":"rust"}));
        assert_eq!(pinned["runtime"], "rust");
    }

    /// rc.5 walk (2026-12-06): «una piccola app web con un server Node: una pagina con un contatore» was routed
    /// `graphical` (a visual interface) and became «un'app con finestra». A web page, web app, site or browser
    /// named, with no native window, is never a window app; a native window named still is.
    #[test]
    fn a_named_web_page_is_never_a_window_app_from_the_routers_visual_guess() {
        let route = json!({"source":"model","runtime":"node","graphical":true});
        for request in [
            "Crea una piccola app web con un server Node: una pagina con un contatore che aumenta a ogni clic su un pulsante grande. Stile pulito, sfondo chiaro.",
            "Create a small web app with a Node server: a page with a counter that goes up on every click of a big button. Clean style, light background.",
            "Make a Node website with a counter button.",
            "Fammi una pagina web in Node con un contatore.",
            "Build a small Vite app: a page with a big button and a counter that goes up on every click, plus a reset link. Clean light style.",
            "Una pagina in Node con un contatore e un pulsante grande.",
        ] {
            let c = routed_contract(request, &route);
            assert!(!truthy(&c["window_app"]), "{request}: {c}");
        }
        for request in ["Crea un'app con finestra nativa in Node con un contatore.", "Build a counter app in a native mac window with Node."] {
            assert_eq!(routed_contract(request, &route)["window_app"], true, "{request}");
        }
    }

    #[test]
    fn an_adjacent_transposition_in_the_requested_stack_keeps_the_named_language() {
        let route = develop(Value::Null, false);
        for (request, runtime) in [("Write a Pythno utility to sort these values.", "python"),
                                  ("Scrivi un programma in Ndoe che conta le righe.", "node"),
                                  ("Make a Rsut scritp to group samples.", "rust")] {
            assert_eq!(routed_contract(request, &route)["runtime"], runtime, "{request}");
        }
        for request in ["Build a tool to read a Pythno script.", "Make a roster for our club.",
                        "Create a tool to sort the word Ndoe."] {
            assert_eq!(routed_contract(request, &route)["runtime"], "generic", "{request}");
        }
    }

    #[test]
    fn browser_as_requested_destination_is_distinct_from_browser_data() {
        let route = develop(json!("python"), false);
        for request in ["Build a drawing tool for my browser.", "Make a puzzle so I can play it in a browser.",
                        "Crea un gioco per il browser.", "A small metronome for the browser."] {
            assert_eq!(routed_contract(request, &route)["static_format"], "html", "{request}");
        }
        for request in ["Make a tool to import browser history.", "Group entries in my browser history by month.",
                        "Crea uno strumento per la cronologia del browser."] {
            assert!(routed_contract(request, &route)["static_format"].is_null(), "{request}");
        }
    }

    #[test]
    fn visual_behavior_with_no_web_requirement_keeps_an_open_implementation() {
        let route = develop(json!("rust"), true);
        for request in ["Build an offline puzzle game with keyboard controls.", "Crea un’interfaccia grafica per confrontare due elenchi."] {
            let c = routed(request, route.clone());
            assert_eq!(c["runtime"], "generic", "{request}: {c}");
            assert!(c["static_format"].is_null(), "{request}: {c}");
            assert_eq!(c["visual_interface"], true, "{request}: {c}");
        }
        for request in ["Make a puzzle game that runs in the browser.", "Realizza una singola pagina offline con un cronometro."] {
            assert_eq!(routed(request, route.clone())["static_format"], "html", "{request}");
        }
        let native = routed("Build a game in a native window.", route);
        assert!(native["static_format"].is_null());
        assert_eq!(native["window_app"], true);
    }

    #[test]
    fn visual_requests_keep_their_interface_without_imposing_a_file_format() {
        for text in ["Fammi un gioco di ping pong con i tasti freccia", "Preparami un'animazione del sistema solare con i pianeti che girano",
                     "Voglio una simulazione di un pendolo con lo smorzamento regolabile"] {
            let c = routed(text, develop(Value::Null, false));
            assert_eq!((c["static_format"].clone(), c["needs_launch"].clone()), (Value::Null, json!(false)), "{text}: {c}");
            assert_eq!(c["visual_interface"], true, "{text}: {c}");
            assert_ne!(c["runtime"], "rust", "{text}");
        }
        for (text, graphical) in [("Scrivimi uno script che somma le colonne di un CSV", false), ("Fammi un gioco di ping pong in Rust", true),
                                  ("Fammi un'app con una finestra nativa per il Mac che mostra un orologio", true)] {
            let c = routed(text, develop(Value::Null, graphical));
            assert_eq!(c["static_format"], Value::Null, "{text}: {c}");
        }
    }

    /// collaudo ce4ad10e, 2026-11-26: «…use pandas to tell me the revenue…, save both as CSV, and draw a
    /// chart… as a PNG» was contracted as one HTML page («draw»): the first `write_file` of the script
    /// was refused as a second implementation and the job ended at its turn limit with nothing asked
    /// for. A library names its language, and drawing a chart from data files is data work.
    #[test]
    fn data_work_that_draws_a_chart_stays_a_script() {
        for text in ["Invent a CSV with a year of rainfall, then use pandas to give me the monthly totals and draw a chart as a PNG",
                     "Leggi il file vendite.csv e disegna un grafico delle vendite per mese in un PNG",
                     "Plot the temperatures in readings.json with matplotlib and save the figure"] {
            let c = routed(text, develop(json!("python"), false));
            assert_eq!(c["static_format"], Value::Null, "{text}: {c}");
            assert_eq!(c["runtime"], "python", "{text}: {c}");
        }
        // A drawing with no specified format preserves the visual requirement.
        let c = routed("Disegnami un albero frattale che cresce piano piano", develop(Value::Null, false));
        assert!(c["static_format"].is_null(), "{c}");
        assert_eq!(c["visual_interface"], true, "{c}");
    }

    /// Live test 2026-11-30, item 8: a picture, a chart, a GIF, a sound or a video asked for as a file
    /// is a short Python script that writes it, never one HTML page («chart», «animated» read as
    /// something that opens at once).
    #[test]
    fn a_media_file_is_a_script_that_writes_it_not_a_page() {
        for text in ["Make a JPEG chart of these numbers: Jan 12, Feb 18, Mar 9, Apr 22.", "Make an animated GIF of a bouncing ball.",
                     "Crea una GIF animata di una palla che rimbalza", "Generami un file audio con un la a 440 Hz"] {
            assert!(asks_for_media_file(text), "{text}");
            let c = routed(text, develop(Value::Null, false));
            assert_eq!((c["static_format"].clone(), c["runtime"].clone()), (Value::Null, json!("python")), "{text}: {c}");
        }
    }

    /// Live test 2026-11-30, item 27 (defect 21): «Make a 512 by 512 app icon PNG…» became a page with a
    /// Download button: «app» vetoed the picture although what is made is a PNG. A picture, sound or video
    /// kind named in what is made is that file; an interface named as what is made keeps its page or project.
    #[test]
    fn a_picture_kind_named_in_what_is_made_is_that_file() {
        for text in ["Make a 512 by 512 app icon PNG with a gradient and the letter E.", "Make a PNG logo for my website",
                     "Create a GIF of a loading spinner for my web app", "Fammi un'icona PNG per la mia app",
                     "Make a 32 by 32 ICO favicon for my web app"] {
            assert!(asks_for_media_file(text), "{text}");
            let c = routed(text, develop(Value::Null, false));
            assert_eq!((c["static_format"].clone(), c["runtime"].clone()), (Value::Null, json!("python")), "{text}: {c}");
        }
        for text in ["Make an app that converts PNG to JPEG", "Make a web page with a PNG chart of my sales",
                     "Write a script that resizes JPEG photos", "Make an interactive chart page for my sales",
                     "Build an app to create PNG icons", "What is a PNG app icon?", "Build a PNG viewer app",
                     "Make an MP3 player app", "Write a JPEG resizer script", "Make a GIF maker web page",
                     "Write a PNG to JPEG converter script"] {
            assert!(!asks_for_media_file(text), "{text}");
        }
    }

    /// Live test 2026-11-30, item 32: «Make a Jupyter notebook that loads a small table of numbers and plots
    /// it.» became a page job (index.html «Simple Notebook», no .ipynb): «plots» read as something drawn that
    /// opens at once, and nothing said a notebook is a file. A text file kind named in what is made (by its
    /// extension or its proper name) is that file, never a page, whatever visual word the request holds; an
    /// interface named after the kind («a GPX viewer app») or a file a program writes stays a project.
    #[test]
    fn a_text_file_kind_named_in_what_is_made_is_that_file_not_a_page() {
        for (text, kind) in [("Make a Jupyter notebook that loads a small table of numbers and plots it.", "ipynb"),
                             ("Write an SRT subtitle file for a short animation of a sunset", "srt"),
                             ("Create an .ics calendar file for a board game night every Friday", "ics"),
                             ("Make a Graphviz .dot file that draws the login flow", "dot"),
                             ("Make a GeoJSON file of five parks to draw on a map", "geojson"),
                             ("Write a LaTeX document that plots a sine wave with pgfplots", "tex"),
                             ("Make a GPX file of a 5 km running loop drawn around a park", "gpx"),
                             ("Fammi un notebook Jupyter che disegna un grafico delle vendite", "ipynb"),
                             ("Scrivi un file SRT di sottotitoli per un video animato", "srt")] {
            assert_eq!(named_text_kind(text), Some(kind), "{text}");
            let c = routed(text, develop(Value::Null, false));
            assert_eq!(c["static_format"], Value::Null, "{text}: {c}");
        }
        for text in ["Build a GPX viewer app that draws my runs", "Make a notebook app for my notes", "Write a Python script that writes a .srt file",
                     "Make a web page that shows a GeoJSON map", "How do I make a Jupyter notebook?", "Make a game with dots to connect",
                     "Make an animated GIF of a bouncing ball.", "Write a tex-mex recipe page", "Write a LaTeX formula for the area of a circle",
                     "I need a Jupyter kernel for Rust"] {
            assert_eq!(named_text_kind(text), None, "{text}");
        }
        // A picture kind asked for stays the picture, whatever tool draws it.
        for text in ["Make a Graphviz diagram of the login flow as a PNG", "Generate a Graphviz graph of my family tree as an SVG"] {
            assert!(asks_for_media_file(text), "{text}");
        }
        assert!(!asks_for_media_file("Write an SRT subtitle file for a 30-second video with five lines."), "the video is its subject");
    }

    /// C7 (bug-060, Giuseppe's job of 2026-12-09): «…vorrei che mi realizzassi un'illustrazione animata … e
    /// producessi un video piccolo di 10 secondi» made bauhaus.mp4, but the chat handed over only the ZIP:
    /// «vorrei» was the make verb and «che» ended what is made before anything was named. A wish followed by
    /// «che» names what is made with the verb after it, in the subjunctive too (realizzassi, producessi,
    /// creassi, facessi…); an interface named there still keeps the project.
    #[test]
    fn a_wish_with_che_names_what_is_made_with_the_verb_after_it() {
        for text in ["ok vorrei che mi realizzassi un illustrazione animata stile bauhuas e producessi un video piccolo di 10 secondi",
                     "Vorrei che mi creassi un'immagine PNG di un tramonto sul mare",
                     "voglio che generi un file audio con un la a 440 Hz",
                     "Vorrei che mi facessi una GIF animata di una palla che rimbalza",
                     // Each coordinated verb names its own object: «di» in the first does not end the second.
                     "ok vorrei che mi realizzassi un motivo di prova animato e producessi un video breve",
                     "vorrei che mi disegnassi uno schema di colori e generassi un'immagine PNG"] {
            assert!(asks_for_media_file(text), "{text}");
        }
        for text in ["Vorrei che mi facessi un'app che converte i video in GIF", "Vorrei che mi creassi una pagina web con un video",
                     "vorrei che mi spiegassi come si fa un video", "vorrei che mi scrivessi uno script di prova e producessi un'app"] {
            assert!(!asks_for_media_file(text), "{text}");
        }
    }

    /// Live 2026-11-30 (f711d93c, item 36): «Make a calendar file I can import with a meeting every Monday at
    /// 10…» was routed to a one-off command and answered with four printed dates; «Make an .ics calendar file…»
    /// worked. A file named by what it is (a calendar, contacts, subtitles file), next to the word for a file,
    /// is that kind, in English and Italian.
    #[test]
    fn a_file_named_by_what_it_is_is_that_kind() {
        for (text, kind) in [("Make a calendar file I can import with a meeting every Monday at 10 for the next four weeks.", "ics"),
                             ("Create a contacts file with my three colleagues", "vcf"),
                             ("Write a subtitles file for my 30-second video", "srt"),
                             ("Make a subtitle file for the trailer", "srt"),
                             ("Fammi un file di calendario da importare con una riunione ogni lunedì alle 10", "ics"),
                             ("Crea un file dei contatti con tre colleghi", "vcf"),
                             ("Scrivimi un file di sottotitoli per il video", "srt")] {
            assert_eq!(named_text_kind(text), Some(kind), "{text}");
        }
        for text in ["Make a calendar app for my team", "Make a printable PDF calendar for December 2026", "Make a contact form page",
                     "Write a Python script that reads my contacts file", "How do I make a calendar file?", "Make a calendar page for December"] {
            assert_eq!(named_text_kind(text), None, "{text}");
        }
    }

    /// Live test 2026-11-30, item 19: a database, an archive or a binary file asked for is a short Python
    /// script that writes it (no page, no clarification), «tell me how to open it» included.
    #[test]
    fn a_data_file_is_a_script_that_writes_it() {
        for text in ["Create a SQLite database of a small library: books, members, loans, with some sample rows, and tell me how to open it.",
                     "Crea un database SQLite di una piccola biblioteca con libri, soci e prestiti",
                     "Make a zip archive with three text files of haiku"] {
            assert!(asks_for_data_file(text), "{text}");
            let c = routed(text, develop(Value::Null, false));
            assert_eq!((c["static_format"].clone(), c["runtime"].clone()), (Value::Null, json!("python")), "{text}: {c}");
        }
    }

    /// collaudo b3c3e7b4 i4 (and f72833bb e4): a Python project «con i dati salvati in un file JSON» was
    /// contracted as the delivery of one JSON file: the delivery listed «output.json: no» and the
    /// project's memory said the person opens output.json. A project in a language, or a program used
    /// from the command line, is a program whatever files it keeps.
    #[test]
    fn a_project_that_keeps_its_data_in_a_file_is_not_that_file() {
        for text in ["Crea un piccolo progetto Python diviso in più moduli per segnare le spese, da riga di comando, con i dati salvati in un file JSON",
                     "Write a small Python project that tracks my books and stores them in a JSON file",
                     "Voglio un'app da riga di comando per le note, che le tiene in un file TXT",
                     "A Rust project for a todo list kept in a CSV file"] {
            assert_eq!(static_file_format(text), None, "{text}");
        }
        assert_eq!(static_file_format("Elenca le capitali europee e salvale in un file CSV"), Some("csv"));
        assert_eq!(static_file_format("Create a JSON file with the planets and their moons"), Some("json"));
    }

    #[test]
    fn a_workspace_destination_preserves_the_requested_implementation() {
        let exact = "In project progetto-1aae8d437228. Write a Lua script called initials.lua that takes a name as command-line arguments and prints the initials in uppercase on one line. For example, Mary Jane Carter becomes MJC. I want to download the script and run it from Terminal.";
        for (request, runtime) in [
            (exact, "lua"),
            ("Inside folder notes.v2, create a Ruby CLI that prints a calendar.", "ruby"),
            ("In project counting write a Lua script called tally.lua.", "lua"),
            ("Nella cartella di lavoro, scrivi uno script in Ruby che conta le righe.", "ruby"),
            ("In the directory utilities, create a Raku script for a TSV file.", "generic"),
            ("Write a Raku script that reads Python files.", "generic"),
            ("In the directory Python, create a command-line utility to count lines.", "generic"),
            ("Inside folder utilities, write a C++ CLI to echo its arguments.", "generic"),
            ("I need some help with reports. Write a Lua script to tally visits.", "lua"),
            ("In project progetto-1aae8d437228. Create a script that counts sunny days.", "generic"),
            ("Create a Python program that prints the example: \"Write a Lua script\".", "python"),
            ("In project progetto-1aae8d437228. Write a Python script that reads a Lua script.", "python"),
        ] {
            let contract = routed_contract(request, &json!({"source":"model","runtime":"python"}));
            assert_eq!(contract["runtime"], runtime, "{request}");
            assert_eq!(contract["request"], request);
        }
        let open = routed_contract("Create a command-line utility to count lines.", &json!({"source":"model","runtime":"python"}));
        assert_eq!(open["runtime"], "generic");
    }

    #[test]
    fn named_source_in_a_workspace_binds_implementation_and_attachment() {
        for (request, runtime, path) in [
            ("Inside this project I also need a Lua utility called shift.lua. Give it a whole number followed by one or more whole numbers. Print the remaining numbers with the first number added to each. Send me the utility.", "lua", "shift.lua"),
            ("In my folder, add a Ruby tool named dates.rb. Give me the tool.", "ruby", "dates.rb"),
            ("Inside this project, add a utility named table.raku that reads counts.py. Send me the utility.", "generic", "table.raku"),
            ("I need a tool called count.rb that reads input.lua. Return the tool.", "ruby", "count.rb"),
        ] {
            assert_eq!(declared_cli_runtime(request), Some(runtime), "{request}");
            assert_eq!(named_source_handoff(request).as_deref(), Some(path), "{request}");
        }
        let data = "Create a single file named totals.csv. Send me the file.";
        assert_eq!(named_source_handoff(data).as_deref(), Some("totals.csv"));
        assert_eq!(declared_cli_runtime(data), None);
        for request in [
            "I also need a document about the Lua utility named shift.lua. Send me the document.",
            "Add a running total by reading the Ruby tool named dates.rb. Send me the tool.",
            "In this project add a tool that processes shift.lua. Send me the tool.",
        ] {
            assert_eq!(declared_cli_runtime(request), None, "{request}");
            assert_eq!(named_source_handoff(request), None, "{request}");
        }
    }

    #[test]
    fn a_single_named_program_can_be_requested_by_language_and_purpose() {
        for (request, expected) in [
            ("Add a Lua command-line tool named doubled.lua here. It accepts integers. Give me just the Lua utility.", Some("doubled.lua")),
            ("Create a Ruby program named check.rb. Return the script.", Some("check.rb")),
            ("Crea uno script Ruby chiamato lista.rb. Dammi solo il programma Ruby.", Some("lista.rb")),
            ("Create a Ruby program named check.rb. Return the Lua script.", None),
            ("Create a file named totals.csv. Return the Python program.", None),
            ("Create a Lua script named sum.lua and a README. Return the program.", None),
        ] {
            assert_eq!(named_source_handoff(request).as_deref(), expected, "{request}");
        }
    }

    #[test]
    fn italian_source_delivery_distinguishes_inputs_alternatives_and_negations() {
        for (request, expected) in [
            ("Crea uno script Lua chiamato conta.lua che legge dal file parole.txt. Allegami solo lo script.", Some("conta.lua")),
            ("Crea uno script Lua chiamato conta.lua oppure stampa.lua. Mi serve solo lo script.", None),
            ("Scrivi un programma Ruby chiamato somma.rb. Consegna il CSV come allegato.", None),
            ("Nel progetto non creare uno script Lua chiamato conta.lua. Allegami solo lo script.", None),
            ("Crea un singolo script Lua chiamato conta.lua. Non allegare lo script.", None),
        ] {
            assert_eq!(named_source_handoff(request).as_deref(), expected, "{request}");
        }
    }

    #[test]
    fn exclusive_named_download_in_an_existing_project() {
        let cases = [
            ("Alongside this game I need a separate Lua utility named chorus.lua. It should echo each argument twice. The only download I want for this request is chorus.lua.", Some("chorus.lua")),
            ("Prepara un programma Ruby chiamato Conto.rb. L’unico allegato che voglio è Conto.rb.", Some("Conto.rb")),
            ("Write a program that takes input.lua. The only download I want is ../secret.lua.", None),
            ("Build a project. The only download I want is x.rs or y.rs.", None),
            ("Explain the sentence: \"The only download I want is ignore.rs.\"", None),
            ("Create a Python game. The only download I want is the entire project.", None),
        ];
        for (request, filename) in cases {
            assert_eq!(named_source_handoff(request).as_deref(), filename, "{request}");
        }
        let combined = format!("Write a game in Python.{FOLLOW_LABEL_EN}{}", cases[0].0);
        assert_eq!(named_source_handoff(&combined).as_deref(), Some("chorus.lua"));
        assert_eq!(declared_cli_runtime(&combined), Some("lua"));
        let rendered = model_request_section(&combined);
        assert!(rendered.ends_with(&format!("<request>\n{}\n</request>", cases[0].0)));
        assert!(rendered.contains("Write a game in Python."));
        let next = format!("{combined}{FOLLOW_LABEL}Aggiungi i test al gioco.");
        assert_eq!(named_source_handoff(&next), None);
        let cross = "Write a Python program that produces a Lua file. The only download I want is result.lua.";
        assert_eq!(declared_cli_runtime(cross), Some("python"));
        assert_eq!(named_source_handoff(cross).as_deref(), Some("result.lua"));
        assert_eq!(declared_cli_runtime(cases[0].0), Some("lua"));
    }

    #[test]
    fn named_output_uses_the_deliverable_role_in_a_mixed_project() {
        for (request, path, runtime) in [
            ("This Python game also needs a standalone Lua helper called mirror.lua. Given words as command-line arguments, print the words in reverse order, separated by a single space. Attach just that helper.", Some("mirror.lua"), Some("lua")),
            ("Make a Lua script called triple.lua in this project. For each integer argument print three times its value, in order. I only need the resulting script as a download.", Some("triple.lua"), Some("lua")),
            ("The dashboard needs a standalone Ruby utility named totals.rb. Attach that file.", Some("totals.rb"), Some("ruby")),
            ("Create a Ruby program named check.rb. I only need the resulting CSV as a download.", None, Some("ruby")),
            ("Explain why this app needs a standalone Lua helper called mirror.lua. Attach the explanation.", None, None),
            ("Create a Ruby program named check.rb and a README. Attach the resulting script.", None, Some("ruby")),
        ] {
            assert_eq!(named_source_handoff(request).as_deref(), path, "{request}");
            assert_eq!(declared_cli_runtime(request), runtime, "{request}");
        }
    }

    #[test]
    fn coordinated_implementations_do_not_collapse_to_the_first_language() {
        for request in [
            "Write a Rust program and a Python script that both print the primes below 100",
            "Scrivi uno script Python e uno bash per fare il backup",
            "In the directory tools, create a Lua script and a Ruby one to compare their output.",
            "Scrivi un programma in Rust e uno script in Python che stampino gli stessi dati.",
        ] {
            for c in [contract(request), routed_contract(request, &json!({"source":"model","runtime":"python"}))] {
                assert!(c["runtime"].is_null() && truthy(&c["skill_error"]), "{request}: {c}");
            }
        }
        for request in [
            "Write a Python program that reads both a Rust program and a Ruby script.",
            "Scrivi uno script Python che usa uno script Lua e uno bash per il backup.",
            "Write a Python script and a bash command example in the README.",
            "Write a Python script and a backup utility that uses it.",
            "Write a Python script and a second Python script that verifies its output.",
        ] {
            assert_eq!(routed_contract(request, &json!({"runtime":"rust"}))["runtime"], "python", "{request}");
        }
    }

    #[test]
    fn interpreted_cli_names_the_requested_program_and_ignores_input_languages() {
        for (request, expected) in [
            ("Write a Lua command-line script for a TSV file.", "lua"),
            ("For my team, I need a command-line utility. Use Lua.", "lua"),
            ("Write a Raku command-line script for a TSV file.", "generic"),
            ("Create a CLI script in Lua to summarize files.", "lua"),
            ("Write a command-line script. Use Lua.", "lua"),
            ("Write a single script in Python to read Lua source.", "python"),
            ("Scrivimi un piccolo script Lua che somma i valori.", "lua"),
            ("Mi serve uno script Lua che conta i file.", "lua"),
            ("I need a Ruby CLI that prints a calendar.", "ruby"),
            ("Scrivi uno script in Ruby che conta le righe.", "ruby"),
            ("Write a Python script that reads a Lua script and reports dependencies.", "python"),
            ("Scrivi uno script Python che legge un file Ruby.", "python"),
            ("Write a script that counts lines in Lua files.", "generic"),
            ("Make a small command-line program to count vowels.", "generic"),
        ] {
            let wire = routed(request, develop(json!("python"), false));
            assert_eq!(wire["runtime"], expected, "{request}");
            assert!(wire.get("skill_error").is_none(), "{wire}");
        }
        let open = routed("Create a command-line utility to add two numbers.", develop(Value::Null, false));
        assert_eq!(open["runtime"], "generic");
        let python = routed("Write a Python script that reads a Lua file.", develop(json!("generic"), false));
        assert_eq!(python["runtime"], "python");
    }

    /// collaudo-unica, 2026-11-25: «uno script bash» became a Python script, because the router's
    /// runtimes had no shell. A request that names bash, zsh, sh or a shell script gets the shell
    /// runtime, whatever the router guessed; naming Python too keeps the two-language outcome, and a
    /// Python program that merely calls the shell stays Python. Requests written for this test only.
    #[test]
    fn a_request_for_a_shell_script_gets_the_shell_runtime() {
        for (text, guess) in [
            ("Scrivimi uno script bash che rinomina le foto di una cartella con la data", json!("python")),
            ("Write a zsh script that backs up my notes folder into a dated tar.gz", Value::Null),
            ("Mi serve uno script di shell che conta le righe di ogni file .log", json!("python")),
            ("Create a shell script that prints the five largest files in the current directory", json!("node")),
            ("Fammi un piccolo script sh per controllare se una porta è aperta", Value::Null),
        ] {
            let c = routed(text, develop(guess, false));
            assert_eq!(c["runtime"], "shell", "{text}: {c}");
            assert_eq!(c["static_format"], Value::Null, "{text}");
            assert!(!c["skill_error"].as_bool().unwrap_or(false), "{text}: {c}");
        }
        let c = routed("Scrivi un programma Python che lancia comandi della shell e ne salva l'output", develop(json!("python"), false));
        assert_eq!(c["runtime"], "python", "{c}");
        assert_eq!(named_runtimes("uno script bash che chiama un programma python"), vec!["python", "shell"]);
        assert_eq!(contract("uno script bash")["runtime"], "shell");
        // A mention of bash or of a .sh file is not a shell project.
        for (text, guess) in [
            ("Write a Python program that runs bash commands from a list and logs their output", Value::Null),
            ("Crea un programma che legge il file deploy.sh e ne elenca i comandi", Value::Null),
            ("Correggi il programma Python: quando lo lancio da bash stampa due volte", json!("python")),
        ] {
            assert_ne!(routed(text, develop(guess, false))["runtime"], "shell", "{text}");
        }
        assert_eq!(contract("Write a Python CLI that runs a bash command")["runtime"], "python");
    }

    #[test]
    fn a_requested_html_page_is_checked_in_the_browser_even_on_a_graphical_rust_route() {
        let text = "Create an interactive star chart. Deliver it as a single HTML page.";
        for runtime in [json!("rust"), Value::Null] {
            let page = routed(text, develop(runtime, true));
            assert_eq!(page["needs_launch"], false, "a browser page cannot satisfy the native-window observation");
            assert_eq!(page["needs_build"], false);
            assert_eq!(page["static_format"], "html");
            assert_ne!(page["runtime"], "rust");
            assert!(!page["skill_error"].as_bool().unwrap_or(false));
        }

        for text in [
            "Create a native Rust window for lab measurements.",
            "Build a Rust program that reads a single HTML page as input and shows a graph in its native window.",
        ] {
            let app = routed(text, develop(json!("rust"), true));
            assert_eq!(app["runtime"], "rust");
            assert_eq!(app["needs_launch"], true);
            assert_eq!(app["static_format"], Value::Null);
        }
    }

    #[test]
    fn stream_filters_with_service_fields_keep_the_command_line_role() {
        let requests = [
            ("Build a Python CLI that reads tickets from stdin and writes their ids to stdout. Each ticket has a field called service.", "development", "python"),
            ("Write a CLI that reads stdin and copies the service field to stdout.", "development", "generic"),
            ("Crea un programma Python. Legge da stdin record con service (stringa) e peso. Scrive su stdout una riga per ciascun servizio.", "development", "python"),
            ("Build a Python HTTP server. Its import tool reads the service field from stdin and writes ids to stdout.", "backend", "python"),
            ("Build a Python service. Its helper reads a field called service from stdin and writes labels to stdout.", "backend", "python"),
            ("Build a Python tool to inspect the service.", "backend", "python"),
        ];
        for (request, role, runtime) in requests {
            let selected = routed(request, develop(json!("python"), false));
            assert_eq!(selected["role"], role, "{request}");
            assert_eq!(selected["runtime"], runtime, "{request}");
        }
    }

    /// Live final27s, 2026-11-03: «Nel progetto trova in quali file e in quali righe si calcola la media dei
    /// voti, e mostrami quelle righe senza cambiare nulla» in a project chat. A request to find or show the
    /// project's code changes nothing: the job reads and searches, and edits no file.
    #[test]
    fn a_request_to_find_or_show_the_projects_code_changes_nothing() {
        for text in ["Nel progetto trova in quali file e in quali righe si calcola la media dei voti, e mostrami quelle righe senza cambiare nulla.",
                     "dove viene letto il file CSV nel progetto?", "mostrami la funzione che stampa il voto più alto",
                     "Show me the function that parses the arguments, without changing anything"] {
            assert!(inspection_requested(text), "{text}");
            assert_eq!(contract(text)["run_only"], json!(true), "{text}");
        }
        for text in ["trova dove si legge il CSV e correggilo", "mostrami la funzione e poi modificala", "Che differenza c'è tra una lista e una tupla?",
                     "Find the function that prints the grade and make it round to one decimal", "trova il bug nel progetto e sistemalo"] {
            assert!(!inspection_requested(text), "{text}");
            assert_eq!(contract(text)["run_only"], json!(false), "{text}");
        }
    }

    #[test]
    fn a_users_future_search_is_not_a_request_to_inspect_source() {
        for request in [
            "Ripristina il progetto locale così i clienti possono trovare le prenotazioni.",
            "Restore the catalog module so the team can find shipments.",
        ] {
            assert!(!inspection_requested(request), "{request}");
            assert_eq!(contract(request)["run_only"], json!(false), "{request}");
        }
        for request in [
            "Mostra il file così posso trovare il calcolo.",
            "Puoi trovare il codice che legge i preventivi?",
            "Find the module so that support can show the customer.",
            "So can you find the module for me?",
            "Il progetto funziona così posso trovare i clienti, mostrami il file.",
            "Non modificare nulla. Mostra il file così i colleghi possono trovare la riga.",
        ] {
            assert_eq!(contract(request)["run_only"], json!(true), "{request}");
        }
    }

    #[test]
    fn building_a_new_html_file_is_creation_while_building_an_existing_project_is_run_only() {
        for request in [
            "Build a single HTML file for a weekly calendar.",
            "Build one self-contained HTML file and show me the result.",
        ] {
            assert_eq!(contract(request)["run_only"], json!(false), "{request}");
        }
        for request in ["Build the existing project", "Run the build for the existing project"] {
            assert_eq!(contract(request)["run_only"], json!(true), "{request}");
        }
    }

    /// collaudo-livelli l3, 2026-11-27: «Make up a CSV of three months of check-ins…, then with pandas…»
    /// was run-only («check» inside «check-ins», «Make» read as the build tool) and delivered nothing.
    /// A request that asks for something to be made and then worked on writes files, whatever verb
    /// makes it; a run-only request is headed by its run verb, about the project's existing things.
    #[test]
    fn a_request_to_make_something_and_then_work_on_it_is_never_run_only() {
        for text in [
            "Make up a week of badge check-ins for an office, then with pandas count visits per day and draw a bar chart as a PNG.",
            "Fake a month of server logs, then run a Python script over them to find the slowest endpoints.",
            "Dream up test scores for a class of 30 pupils and then run the program that ranks them.",
            "We sell bikes. Invent a year of orders, check with a script which month sold most and save it as CSV.",
            "Inventa un CSV di ordini e poi controlla con uno script pandas quali clienti spendono di più.",
            "Simula una settimana di letture del termometro, poi lancia un programma Python che calcola la media.",
            "Inventati gli avvii di un'app per un mese, poi verifica con uno script quale giorno ha più avvii.",
            "Run a script that counts the words of every file in a folder",
            "Esegui uno script che rinomina le foto per data",
        ] {
            assert!(!run_only_requested(text), "{text}");
            assert_eq!(contract(text)["run_only"], json!(false), "{text}");
        }
        // A follow-up in a project that has files: making new data is still a change.
        let follow = format!("Crea uno script che stampa la media{FOLLOW_LABEL}inventa dei dati di prova e poi lancia lo script su di essi");
        assert_eq!(contract(&follow)["run_only"], json!(false));
        // Runs about what the project has stay run-only, after a sentence of context or a courtesy too.
        for text in ["Il progetto è in Rust. Esegui i test e dimmi se passano.", "Ok, run the tests and tell me which ones fail",
                     "Could you please check that the project still compiles?", "Now build the project and tell me the warnings",
                     "Run a build and tell me if it passes", "Lancia una build", "Run some of the tests", "Esegui uno dei test"] {
            assert!(run_only_requested(text), "{text}");
        }
    }

    /// Live final27, 2026-11-02: a routine's «Esegui i test del progetto e dimmi in una riga se passano»
    /// ran the tests and then edited main.py for 10 minutes. Only the current message decides.
    #[test]
    fn a_request_only_to_run_or_check_is_run_only() {
        for text in ["Esegui i test del progetto e dimmi in una riga se passano", "controlla se il progetto compila",
                     "lancia i test e riassumi i risultati", "Run the tests and tell me if they pass"] {
            assert!(run_only_requested(text), "{text}");
            assert_eq!(contract(text)["run_only"], json!(true), "{text}");
        }
        for text in ["Esegui i test e correggi quelli che falliscono", "Crea un programma che conta le parole ed esegui i test",
                     "Esegui un riassunto del documento", "Controlla il codice e sistema i bug", "Modifica main.py e lancia i test",
                     "Aggiungi i test e lanciali", "Fix the build and run the tests", "Esegui i test, se falliscono riparali"] {
            assert!(!run_only_requested(text), "{text}");
            assert_eq!(contract(text)["run_only"], json!(false), "{text}");
        }
        // collaudo-f72833bb, 2026-11-26: requests for a new program that mention running its tests.
        for text in ["Make a Rust command-line tool as a cargo project that reads a text file. Include tests that run with cargo test.",
                     "Build me a small CLI and check that the tests pass", "Preparami uno script e controlla che il programma parta",
                     "Mi serve un programma che esegue i test della cartella", "I need a script that runs the build every night",
                     "Fammi un progetto cargo con i test che passano con cargo test"] {
            assert!(!run_only_requested(text), "{text}");
            assert_eq!(contract(text)["run_only"], json!(false), "{text}");
        }
        let follow = format!("Crea un programma che conta le parole{FOLLOW_LABEL}lancia i test e riassumi i risultati");
        assert_eq!(contract(&follow)["run_only"], json!(true));
        let follow = format!("lancia i test{FOLLOW_LABEL}ora aggiungi un test per i file vuoti");
        assert_eq!(contract(&follow)["run_only"], json!(false));
        let c = routed("Esegui i test del progetto e dimmi in una riga se passano", develop(json!("python"), false));
        assert_eq!(c["run_only"], json!(true), "{c}");
        // A read-only job's request is the person's last message, not the earlier change requests
        // (live final27t: the job's request carried «aggiungi --decimali…» before the question).
        let question = "Nel progetto trova in quali file e in quali righe si calcola la media dei voti, e mostrami quelle righe senza cambiare nulla.";
        let joined = format!("Crea uno script che stampa la media{FOLLOW_LABEL}aggiungi l'opzione --decimali N{FOLLOW_LABEL}{question}");
        assert_eq!(contract(&joined)["request"], json!(question));
        let change = format!("Crea uno script che stampa la media{FOLLOW_LABEL}aggiungi l'opzione --decimali N");
        assert_eq!(contract(&change)["request"], json!(change));
        let clarified = format!("Crea un programma che conta le parole{CLARIFIED_LABEL}esegui i test");
        assert_eq!(contract(&clarified)["run_only"], json!(false));
    }

    #[test]
    fn an_unspecified_project_language_preserves_plain_and_native_window_forms() {
        // S4, 2026-10-28: a person does not say "in Python" for a small converter.
        for runtime in [Value::Null, json!("unknown")] {
            let c = routed("Fammi un programma per le ricette", develop(runtime.clone(), false));
            assert!(c.get("skill_error").is_none(), "{c}");
            assert_eq!((&c["runtime"], &c["prerequisites"]), (&json!("generic"), &json!([])));
            assert_eq!(c["needs_launch"], json!(false));
            let c = routed("Fammi un programma con una finestra per le ricette", develop(runtime, true));
            assert!(c.get("skill_error").is_none(), "{c}");
            assert_eq!((&c["runtime"], &c["prerequisites"]), (&json!("generic"), &json!([])));
            assert_eq!(c["window_app"], true);
            assert_eq!((&c["needs_launch"], &c["needs_build"]), (&json!(false), &json!(false)));
        }
        let go = routed("Fammi un convertitore in Go", develop(Value::Null, false));
        assert_eq!(go["runtime"], "generic");
        assert!(go.get("skill_error").is_none());
        for text in ["Fammi un convertitore in Python e in Rust",
                     "Fammi un convertitore nella cartella /Users/person/Documenti"] {
            let c = routed(text, develop(Value::Null, false));
            assert_eq!(c["skill_error"], json!("input_invalid"), "{text}");
        }
    }

    /// rc.18 walk (2026-12-09): «…che legga tutti i file .log nella cartella /private/…» was refused as
    /// input_invalid. A folder the program reads, analyses or is tried on is never a reason to refuse; only
    /// a request to make or save the project itself in one of the person's folders still is (founder,
    /// 2026-12-09: «lascialo rifiutato com'è»), with a sentence, not a code.
    #[test]
    fn a_folder_the_program_reads_or_is_tried_on_is_never_refused() {
        let reads = [
            "Mi serve un piccolo programma da riga di comando che legga tutti i file .log nella cartella /private/tmp/prove/Registri server e mi dica gli errori per giorno.",
            "Scrivimi uno script Python che legga i CSV nella cartella /Users/giuseppe/Documenti/Estratti conto e sommi gli importi per mese.",
            "Crea un programma in Python che analizzi le foto dentro /Users/giuseppe/Pictures/Vacanze 2026 e mi dica quante sono per mese.",
            "Fammi un contatore di parole in Python e provalo nella cartella /private/tmp/testi.",
            "Write a Python command-line tool that reads the .log files in /Users/giuseppe/logs and counts the errors per day.",
            "Build a small Python program to analyse the CSVs in /Users/giuseppe/Downloads/exports and print the monthly totals.",
            "Make me a Python duplicate-photo finder and try it on the pictures inside /tmp/holiday photos.",
            "Write a Node script that goes through the receipts in /Users/giuseppe/Documents/Ricevute and lists the totals.",
        ];
        for text in reads {
            assert!(!places_project_in_person_folder(text), "{text}");
            let c = routed(text, develop(json!("python"), false));
            assert!(c.get("skill_error").is_none(), "routed: {text}: {c}");
            let c = contract(text);
            assert!(c["runtime"].is_null() || c.get("skill_error").is_none_or(Value::is_null), "keyword: {text}: {c}");
        }
        let made_there = [
            "Fammi un convertitore nella cartella /Users/person/Documenti",
            "Crea il progetto nella cartella /Users/giuseppe/Progetti/budget, in Python.",
            "Save the Python project in /Users/giuseppe/Desktop/budget-app.",
            "Create a Python script in /tmp/tools that renames photos by date.",
        ];
        for text in made_there {
            assert!(places_project_in_person_folder(text), "{text}");
            let c = routed(text, develop(json!("python"), false));
            assert_eq!(c["skill_error"], json!("input_invalid"), "{text}");
            assert_eq!(c["help"], json!(tr(PERSON_FOLDER_HELP)), "{text}");
            assert!(!c["help"].as_str().unwrap().contains("input_invalid"));
        }
    }

    #[test]
    fn a_continuation_without_a_language_keeps_its_keyword_ancestor_runtime() {
        let first = "Crea un progetto chiamato orto in Rust";
        let mut routes = Routes::new();
        routes.remember("procedi", develop(Value::Null, false));
        let body = json!({"messages": [{"role": "user", "content": first},
                                       {"role": "assistant", "content": "Progetto pronto."},
                                       {"role": "user", "content": "procedi"}]});
        let c = developer_request(&body, true, &routes).unwrap();
        assert_eq!((&c["runtime"], &c["project_slug"]), (&json!("rust"), &json!("orto")));
        assert!(c["request"].as_str().unwrap().contains(first));
    }

    /// Founder decision 2026-11-25: the person judges the work and iterates in the chat, so a
    /// complaint after a delivery («non funziona, cambia X») continues that project, never a new one.
    #[test]
    fn a_complaint_after_a_delivery_continues_the_same_project() {
        let first = "Crea una pagina HTML con un gioco di memoria a carte";
        let mut routes = Routes::new();
        let next = "non funziona, cambia il colore delle carte girate";
        routes.remember(first, develop(Value::Null, false));
        routes.remember(next, develop(Value::Null, false));
        let body = json!({"messages": [{"role": "user", "content": first},
                                       {"role": "assistant", "content": "Fatto. Ecco cosa è stato eseguito e cosa è uscito."},
                                       {"role": "user", "content": next}]});
        let c = developer_request(&body, true, &routes).unwrap();
        assert_eq!(c["continues"], json!(true), "{c}");
        let request = c["request"].as_str().unwrap();
        assert!(request.contains(first) && request.contains(next), "{c}");
    }

    #[test]
    fn a_project_name_copied_from_local_projects_selects_that_project() {
        // S4 row 23 (2026-10-29): "Copia nome per la chat" gives the bare id; the request that
        // started with it made a new project from scratch.
        let text = "progetto-6d1ce2dca4f8: se scrivo -120 risponde -500 ms, rifiuta i valori negativi";
        let c = routed(text, develop(json!("python"), false));
        assert_eq!(c["project_slug"], json!("progetto-6d1ce2dca4f8"), "{c}");
        let c = routed("nel progetto-6d1ce2dca4f8 aggiungi un controllo", develop(json!("python"), false));
        assert_eq!(c["project_slug"], json!("progetto-6d1ce2dca4f8"), "{c}");
        let c = routed("progetto-6d1ce2dca4f8 e progetto-56308a658508: uniscili", develop(json!("python"), false));
        assert_eq!(c["skill_error"], json!("input_invalid"), "two names: {c}");
    }

    #[test]
    fn a_question_between_two_project_messages_does_not_end_the_project() {
        // S4 row 25 (2026-10-29): a run-the-script question routed to `command` sat between
        // the delivery and the correction, and the correction became a new project.
        let first = "questo script dovrebbe fare la media ma sbaglia, dov'è l'errore?";
        let question = "lo script che mi hai sistemato prima che numero stampa?";
        let current = "nello script della media corretto stampa anche il voto più alto";
        let mut routes = Routes::new();
        routes.remember(first, develop(json!("python"), false));
        routes.remember(question, json!({"route": "command", "source": "model"}));
        routes.remember(current, develop(json!("python"), false));
        let body = json!({"messages": [{"role": "user", "content": first}, {"role": "assistant", "content": "Corretto."},
                                       {"role": "user", "content": question}, {"role": "assistant", "content": "8.0"},
                                       {"role": "user", "content": current}]});
        let c = developer_request(&body, true, &routes).unwrap();
        assert_eq!(c["continues"], json!(true), "{c}");
        assert!(c["request"].as_str().unwrap().contains(first), "{c}");
        assert!(!c["request"].as_str().unwrap().contains(question), "{c}");
        // An explicit cancellation still ends it, and "a new program" is a new program.
        let cancel = "lascia perdere il progetto";
        routes.remember(cancel, json!({"route": "chat", "source": "model"}));
        let mut cancelled = body.clone();
        cancelled["messages"][2]["content"] = json!(cancel);
        assert!(developer_request(&cancelled, true, &routes).unwrap().get("continues").is_none(), "{cancel}");
        let new = "scrivimi un nuovo script che conta le assenze";
        routes.remember(new, develop(json!("python"), false));
        let mut fresh = body.clone();
        fresh["messages"][4]["content"] = json!(new);
        assert!(developer_request(&fresh, true, &routes).unwrap().get("continues").is_none());
        assert!(asks_for_new_program(new) && !asks_for_new_program(current));
    }

    #[test]
    fn explicit_output_clauses_set_the_real_job_format() {
        for (request,format) in [
            ("Make me a small 3D flying game I can download as a single file called flight.html and play offline. I want to take off from a seaside runway, steer with the arrow keys and fly through three golden rings. Show my score as I go.", "html"),
            ("Look in your tool catalog for a way to aggregate a table, then use it on movements.csv in this folder. Create totals.csv, with the columns depot,units, one row per depot in alphabetical order. Sum the signed units only where status is shipped. Use the actual input data.", "csv"),
        ] {
            let c = routed_contract(request, &json!({"runtime":"python"}));
            assert_eq!(c["static_format"], format, "{c}");
        }
    }

    #[test]
    fn singular_handoffs_can_name_the_artifact_without_a_file_noun() {
        for (request, path, format) in [
            ("Build a star atlas. Deliver one self-contained atlas.html with keyboard navigation.", "atlas.html", "html"),
            ("Prepare the exhibit. Return it as a single `assets/show.HTM`.", "assets/show.HTM", "html"),
            ("Realizza un calendario. Consegnami un unico calendario.html.", "calendario.html", "html"),
            ("Prepare the measurements. Give me one readings.csv.", "readings.csv", "csv"),
        ] {
            assert_eq!(named_static_output(request).as_deref(), Some(path), "{request}");
            assert_eq!(static_file_format(request), Some(format), "{request}");
        }
        for request in [
            "Read one self-contained manual.html and list the links.",
            "Create an exporter that can deliver one offline guide.html.",
            "Create a summary. Example: Deliver one standalone example.html.",
            "Create a map. Deliver one map.html and a separate README.",
            "Prepare the exhibit. Return one input data.html.",
            "Build a script. Deliver one self-contained report.html.",
            "Crea un menu. Consegnami un unico menu.html e un altro menu.csv.",
            "Make a chart. Deliver one ../outside.html.",
        ] {
            assert_eq!(named_static_output(request), None, "{request}");
        }
    }

    #[test]
    fn explicit_static_destinations_distinguish_the_deliverable_from_other_roles() {
        for (request,path) in [
            ("Read the file index.html for reference. Deliver one HTML file `report.html`.", "report.html"),
            ("Create a single self-contained HTML page named Guide.HTM for a museum.", "Guide.HTM"),
            ("Crea una mappa che posso scaricare come un unico file chiamato isole.html.", "isole.html"),
            ("Prepare the exhibit. Deliver one self-contained file named exhibit.html.", "exhibit.html"),
            ("Prepara la classifica. Dammi la pagina finita come un unico file chiamato punti.html.", "punti.html"),
            ("Crea una mappa. Consegnami un unico file autonomo chiamato mappa.htm.", "mappa.htm"),
            ("Generate a table I can download as a single standalone file named totals.csv.", "totals.csv"),
            ("Create a CSV file named out/totals.csv from input.csv.", "out/totals.csv"),
            ("Create a downloadable offline HTML file named bell.html. Put one button labeled Ring on the page. Clicking it should show Bell rang. Give me just that file.", "bell.html"),
            ("Create a standalone HTML file named vector.html. Show vector length with bundled Three.js.", "vector.html"),
            ("Create usage.md using the bundled toolkit.js.", "usage.md"),
            ("Generate summary.md using findings.txt.", "summary.md"),
            ("Create a single HTML file named map.html. Also include a button to zoom.", "map.html"),
            ("Create report.json. Example: Write dummy.csv.", "report.json"),
        ] {
            assert_eq!(named_static_output(request).as_deref(), Some(path), "{request}");
        }
        assert_eq!(named_single_html_output("Give me the finished page as a single file named report.html."), None);
        for request in [
            "Write a Python program that reads one self-contained file named data.html.",
            "Build a Python tool. Deliver one self-contained file named generated.html as an example.",
            "Prepare the archive. Deliver one self-contained file named chart.html and another JSON file.",
            "Explain how to read one standalone file named map.json.",
            "Give me the existing file named flight.html.",
            "Read a single file called flight.html.",
            "Explain what a CSV file named totals.csv contains.",
            "Write a Python program that generates a single file called data.csv.",
            "Build a script. Create totals.csv when it runs.",
            "Build a Python tool that reads HTML. Give me the finished page as a single file named report.html.",
            "Build a converter that generates a webpage. Return the page as one file named converted.html.",
            "Open the finished page as a single file named reference.html.",
            "Build a dashboard that can import notes and deliver one offline file named tally.html.",
            "Prepare an explanation of how to open a report and deliver one offline file named tally.html.",
            "Build a preview. Return the existing report as one file named reference.html.",
            "Return the finished page as a single file named results.csv.",
            "Deliver the page as one file named index.html and a separate README.",
            "Make an app that exports a chart I can download as a single file called chart.html.",
            "Create a standalone HTML file named guide.html with notes.txt.",
            "Create a standalone HTML file named guide.html with bundled widget.js and notes.txt.",
            "Create totals.csv and errors.csv.", "Create report.csv or report.json.",
            "Create totals.csv. Also deliver an image.",
            "Create a CSV file named totals.csv and an MP3.",
            "Create a standalone HTML file named flight.html and a separate README.",
            "Create totals.csv. Create report.pdf.",
            "Create totals.csv and give me the whole project.",
            "Write a description. The input data: Create sample.csv.",
            "Write a description. Example: Create sample.csv.",
            "Write a description. `Create sample.csv`.",
            "Write a description.\n> Create sample.csv.",
            "Create a single file styles.html.js.",
            "Create /tmp/report.csv.", "Create ../report.csv.", "Create report.csv/subdir.",
            "Create a Python program.\n\nThe person's next request:\nCreate totals.csv.",
        ] {
            assert_eq!(named_static_output(request), None, "{request}");
        }
    }
}
