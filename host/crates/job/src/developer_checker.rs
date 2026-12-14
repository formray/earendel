//! Port of `developer_checker`: the acceptance contract and the independent checker (0.3.1;
//! design: docs/acceptance-checks.md).
//!
//! 2026-10-28 native chat: a program was delivered as "Progetto verificato" while its output never
//! changed with its input. The word came from "no review concern", not from anything a person would
//! have seen. Here the contract (2-4 checks "given this input, a person sees this", written from the
//! request alone before any code) is run on the delivered artifact by a checker that sees neither the
//! code nor Arc's tests, with universal sanity checks (output exists, follows its input, survives a
//! small change). The delivery's first words come from that verdict ([`headline`]), never from the model.
//!
//! Semantics follow the Python module line by line; `tests/rust_port/developer_checker_diff.py` holds
//! the two hosts identical on the pure functions.

use earendel_sandbox::check_profile::CheckProfile;
use earendel_i18n::{tr, trf};
use std::sync::OnceLock;

use pycompat::text;
use serde_json::Value;

use crate::pyshared::Fut;
use crate::jobs_host::{JobError, Workspace, JR};
use crate::jobs_py::{self as py, get};

pub const VISION_LIMIT_S: i64 = 120;
pub const IMAGE_SUFFIXES: [&str; 8] = [".png", ".jpg", ".jpeg", ".gif", ".bmp", ".tif", ".tiff", ".webp"];


fn embedded(cell: &'static OnceLock<Value>, raw: &'static str) -> &'static Value {
    cell.get_or_init(|| serde_json::from_str(raw).expect("embedded schema"))
}
pub fn contract_schema() -> &'static Value {
    static CELL: OnceLock<Value> = OnceLock::new();
    embedded(&CELL, include_str!("../texts/checker_contract_schema.json"))
}

pub fn vision_schema() -> &'static Value {
    static CELL: OnceLock<Value> = OnceLock::new();
    embedded(&CELL, include_str!("../texts/checker_vision_schema.json"))
}

/// The delivery's reasons, written by the host (Italian, like every chat text), in priority order.
const REASONS: [(&str, &str); 19] = [
    ("no_contract", "non ho potuto preparare le prove per usarlo come lo useresti tu, quindi nessuno l’ha visto funzionare"),
    ("not_runnable", "non c’è niente da eseguire che io possa provare come lo useresti"),
    ("missing_command", "il comando con cui lo useresti non c’è nel progetto"),
    ("not_executed", "non sono riuscito a eseguire il programma come lo useresti"),
    ("derived_mismatch", "un valore che la prova aveva ricavato dalla richiesta non compare nel risultato: non so se sbaglia la prova o il programma"),
    ("no_expected_values", "le prove sono andate a buon fine ma nessuna aveva un valore atteso da confrontare, quindi nessuno ha verificato che i risultati siano giusti"),
    ("check_failed", "una prova dell’host non è passata e il lavoro è stato consegnato così com’è, senza rifarlo"),
    ("target_not_found", "un controllo che la prova doveva usare non c’è nella pagina: la prova, scritta prima della pagina, non si è potuta fare"),
    ("not_exercised", "la pagina è stata aperta e guardata, ma nessuno l’ha usata: nessun clic, tasto o trascinamento"),
    ("stale", "il codice è cambiato dopo l’ultima prova, quindi la versione consegnata non è stata provata"),
    ("program_failed", "il programma si è fermato o non ha risposto in una delle prove"),
    ("no_output", "in una delle prove il programma non ha mostrato niente"),
    ("input_ignored", "con dati diversi il programma ha dato esattamente lo stesso risultato, quindi sembra ignorare i dati che riceve"),
    ("not_coherent", "con un piccolo cambiamento ai dati il programma si è fermato o non ha mostrato niente"),
    ("traceback", "con un file che non esiste il programma ha mostrato un errore interno invece di un messaggio chiaro"),
    ("not_repeatable", "rilanciato sugli stessi file, il programma li ha cambiati una seconda volta"),
    ("missing_text", "in una delle prove il risultato non contiene quello che la richiesta fa aspettare"),
    ("not_matched", "in una delle prove il risultato non corrisponde a quello che la richiesta fa aspettare"),
    ("not_judged", "non ho potuto confrontare il risultato di ogni prova con quello che ti aspetti"),
];
const BLOCKING: [&str; 9] =
    ["missing_command", "program_failed", "no_output", "input_ignored", "not_coherent", "traceback", "not_repeatable", "missing_text", "not_matched"];

fn reason_text(code: &str) -> Option<&'static str> {
    REASONS.iter().find(|(k, _)| *k == code).map(|(_, v)| tr(v))
}
fn blocking(code: &str) -> bool {
    BLOCKING.contains(&code)
}











/// The reasons for which nobody saw the program work: no contract, no run, no such command.
const NEVER_RAN: [&str; 3] = ["no_contract", "not_executed", "missing_command"];

/// Whether the checker never managed to run the delivered program the way the person would.
pub fn never_ran(acceptance: &Value) -> bool {
    if get(acceptance, "state").as_str() == Some("observed_pass") {
        return false;
    }
    let code = get(acceptance, "reason").as_str().filter(|c| !c.is_empty()).unwrap_or("no_contract");
    NEVER_RAN.contains(&code)
}

/// Arc's account without the sentences that call the program verified or working, for a delivery
/// nobody saw run (live test 2026-10-30, b2: a validator that refused valid codes, summed up by Arc
/// as all tests passing). What it built and which tests pass stays.
pub fn without_verified_claims(summary: &str) -> String {
    const CLAIMS: [&str; 8] = ["verificat", "verified", "funziona correttamente", "funzionano correttamente", "tutto funziona",
                                "funzionante", "works correctly", "pronto all"];
    // A line that opens with one of these labels is Arc's account of its checks: it goes whole, with the
    // list under it when the label stands alone.
    const LABELS: [&str; 5] = ["verified:", "verification:", "verificato:", "verifica:", "verifiche:"];
    let claims = |text: &str| {
        let lowered = text.to_lowercase();
        CLAIMS.iter().any(|w| lowered.contains(w))
    };
    let mut kept = String::new();
    let mut in_label = false;
    for line in summary.split_inclusive('\n') {
        let head = line.trim_start().trim_start_matches(['-', '*', '•', '#', ' ']).to_lowercase();
        let listed = line.trim_start().starts_with(['-', '*', '•']) || line.trim_start().chars().next().is_some_and(|c| c.is_ascii_digit());
        if let Some(label) = LABELS.iter().find(|l| head.starts_with(*l)) {
            in_label = head[label.len()..].trim().is_empty();
            continue;
        }
        if in_label && listed {
            continue;
        }
        in_label = false;
        // A sentence ends at «.», «!» or «?» before a space or the line's end, never inside a name
        // (live 2026-11-30: the dot of `main.js` cut «…life-cycle test.js` confirmed…»).
        let chars: Vec<char> = line.chars().collect();
        let mut sentence = String::new();
        for (i, c) in chars.iter().enumerate() {
            sentence.push(*c);
            if matches!(c, '.' | '!' | '?') && chars.get(i + 1).is_none_or(|n| n.is_whitespace()) {
                if !claims(&sentence) {
                    kept.push_str(&sentence);
                }
                sentence.clear();
            }
        }
        if !claims(&sentence) {
            kept.push_str(&sentence);
        }
    }
    kept.trim().to_string()
}











fn strs(v: &Value) -> Vec<String> {
    py::list(v).iter().map(py::str_of).collect()
}


// Observation ------------------------------------------------------------------
















// Running ----------------------------------------------------------------------

/// `vision(prompt, image)` -> {'matches', 'saw'}.
pub trait Vision {
    fn see<'a>(&'a self, prompt: String, image: Vec<u8>) -> Fut<'a, JR<Value>>;
}






/// The script a check runs: the command's own (`python3 main.py`), or, for the interpreter alone,
/// the first argument (`python3` + `temp_converter.py 100 F`). None for a compiled program.
pub fn script_of(contract: &Value, given: &Value) -> Option<String> {
    let command = strs(get(contract, "command"));
    if !command.first().is_some_and(|c| crate::developer_acceptance::INTERPRETERS.contains(&c.as_str())) {
        return None;
    }
    let script = match command.get(1) {
        Some(script) => script.clone(),
        None => strs(get(given, "args")).into_iter().next()?,
    };
    let lower = script.to_lowercase();
    crate::developer_acceptance::SOURCE_SUFFIXES.iter().any(|x| lower.ends_with(x)).then_some(script)
}


pub fn source_paths(workspace: &dyn Workspace) -> Vec<String> {
    match workspace.list_files() {
        Ok(rows) => py::list(&rows).iter().filter_map(|r| get(r, "path").as_str().map(str::to_string)).collect(),
        Err(_) => Vec::new(),
    }
}


























// The host's word -------------------------------------------------------------

/// `labelled_verified(result)`: the one test for "Progetto verificato", for the chat and the bench.
pub fn labelled_verified(_result: &Value) -> bool {
    // No delivery is labelled verified any more (founder decision 2026-11-25); receipts and the bench
    // keep the field, always false.
    false
}

/// The first sentence of a delivery whose job changed no file.
const NO_CHANGES_HEADLINE: &str = "Nessuna modifica: non ho cambiato nessun file del progetto. Se la richiesta chiedeva di cambiare o costruire qualcosa, non è stato fatto; qui sotto c\u{2019}è solo la mia risposta.";

/// The first sentence of a delivery for a request that only ran or checked the project.
const RUN_ONLY_HEADLINE: &str = "Solo esecuzione, come chiedevi: non ho cambiato nessun file del progetto. Qui sotto c\u{2019}è quello che ho eseguito e visto; se propongo una correzione, non l\u{2019}ho applicata.";
const RUN_ONLY_CHANGED_HEADLINE: &str = "Solo esecuzione, come chiedevi, ma un comando eseguito ha cambiato file del progetto: controllali in Rivedi o annulla. Qui sotto c\u{2019}è quello che ho eseguito e visto.";

/// `reservation(acceptance)`: the host's sentence for a delivery not observed passing.
pub fn reservation(acceptance: &Value) -> String {
    let code = get(acceptance, "reason").as_str().filter(|c| !c.is_empty()).unwrap_or("no_contract");
    let reason = reason_text(code).unwrap_or_else(|| reason_text("no_contract").unwrap());
    let detail = text::strip(&py::str_or_empty(get(acceptance, "detail"))).to_string();
    if !detail.is_empty() && blocking(code) { format!("{reason} ({detail})") } else { reason.to_string() }
}

/// `headline(verification, concerns, acceptance)`: the first sentence of a delivery.
pub fn headline(_verification: &str, concerns: &Value, acceptance: &Value) -> JR<String> {
    // No verdict, no label (founder decision 2026-11-25): the first sentence says what happened; what
    // ran follows as facts ([`facts_text`]) before the download line.
    // The job stopped at a limit and delivers its files as they are (collaudo-02b1e52a n1): said first.
    // Checks that passed before turns that changed nothing are a delivery like any other: its answer
    // says what was made first and keeps this reason in its details (live 2026-11-30, G3).
    if let Some(limit) = get(acceptance, "limit").as_str().filter(|l| *l != "checks_passed_quiet") {
        return Ok(limit_headline(limit).to_string());
    }
    match get(acceptance, "state").as_str() {
        // The job changed no file: said plainly (founder's check of 2076f7a7).
        Some("no_changes") => Ok(tr(NO_CHANGES_HEADLINE).to_string()),
        Some("run_only") => Ok(if py::truthy(get(acceptance, "changed")) { tr(RUN_ONLY_CHANGED_HEADLINE) } else { tr(RUN_ONLY_HEADLINE) }.to_string()),
        _ => {
            let mut line = tr("Fatto.").to_string();
            // The plan engine (migrations, read-only sources) still reads its code once: its notes are
            // said as notes, never as a verdict.
            if let Some(concerns) = concerns.as_str().filter(|c| !c.trim().is_empty()) {
                let words = text::split_ws(&concerns.replace("Not delivered. Verified problems:", "")).join(" ");
                line.push_str(&trf!(" Rileggendo il codice ho notato: {}.", text::rstrip_chars(text::head(&words, 600), ".")));
            } else if py::truthy(concerns) {
                return Err(JobError::raise("AttributeError", "'object' has no attribute 'replace'"));
            }
            Ok(line)
        }
    }
}

/// The first sentence of a delivery made at a limit («turn_limit», «time_limit», «no_progress»,
/// «checks_passed_quiet», «no_tool_calls», «model_failed», «error», «cut_off»): the
/// files are delivered as they are, with what ran below.
pub fn limit_headline(limit: &str) -> &'static str {
    match limit {
        "time_limit" => earendel_i18n::pick(
            "Mi sono fermato al limite di tempo del lavoro prima di finire: ti consegno i file come sono, con quello che è stato eseguito.",
            "I stopped at the job's time limit before finishing: here are the files as they are, with what ran.",
        ),
        "no_tool_calls" => earendel_i18n::pick(
            "Mi sono fermato perché ho risposto più volte senza chiamare uno strumento: ti consegno i file come sono, con quello che è stato eseguito.",
            "I stopped because I replied several times without calling a tool: here are the files as they are, with what ran.",
        ),
        "model_failed" => earendel_i18n::pick(
            "Mi sono fermato perché il modello ha dato lo stesso errore tre volte di fila: ti consegno i file come sono, con quello che è stato eseguito.",
            "I stopped because the model failed the same way three times in a row: here are the files as they are, with what ran.",
        ),
        "error" => earendel_i18n::pick(
            "Mi sono fermato per un errore e non ho potuto continuare: ti consegno i file come sono, con quello che è stato eseguito.",
            "I stopped on an error and could not go on: here are the files as they are, with what ran.",
        ),
        "cut_off" => earendel_i18n::pick(
            "Mi sono fermato perché tre risposte di fila sono state troncate prima della fine: ti consegno i file come sono, con quello che è stato eseguito.",
            "I stopped because three replies in a row were cut off before their end: here are the files as they are, with what ran.",
        ),
        "checks_passed_quiet" => earendel_i18n::pick(
            "Mi sono fermato perché i controlli erano passati e i miei turni successivi non hanno cambiato nessun file: ti consegno i file come sono, con quello che è stato eseguito.",
            "I stopped because the checks passed and my next turns changed no file: here are the files as they are, with what ran.",
        ),
        "no_progress" => earendel_i18n::pick(
            "Mi sono fermato perché le mie ultime chiamate venivano rifiutate o ripetute di fila: ti consegno i file come sono, con quello che è stato eseguito.",
            "I stopped because my last calls were refused or repeated one after another: here are the files as they are, with what ran.",
        ),
        _ => earendel_i18n::pick(
            "Mi sono fermato al limite dei turni del lavoro prima di finire: ti consegno i file come sono, con quello che è stato eseguito.",
            "I stopped at the job's turn limit before finishing: here are the files as they are, with what ran.",
        ),
    }
}

/// A run's output as a person reads it in the delivery: of a Python traceback, the error it ends
/// with; a message repeated over and over, once; the same line twice in a row, once.
pub fn readable_excerpt(excerpt: &str) -> String {
    let text = excerpt.trim();
    if text.contains("Traceback (most recent call last)") {
        // The last «SomethingError: …» (or Exception, KeyboardInterrupt, SystemExit) to the end.
        let found = pycompat::pyre!(r"(?:^|\s)([A-Za-z_][\w.]*(?:Error|Exception|Interrupt|Exit)\b(?::[^\n]*)?)");
        if let Some(last) = found.finditer(text).last() {
            return last.group(1).unwrap_or(last.as_str()).trim().to_string();
        }
    }
    // One message said n times on one line: «A A A» → «A».
    let words: Vec<&str> = text.split_whitespace().collect();
    for size in 1..=words.len() / 2 {
        if words.len() % size == 0 && words.chunks(size).all(|c| c == &words[..size]) {
            return words[..size].join(" ");
        }
    }
    let mut lines: Vec<&str> = Vec::new();
    for line in text.lines() {
        if lines.last() != Some(&line) {
            lines.push(line);
        }
    }
    lines.join("\n")
}

/// The note a job leaves when some of its commands ran in the Mac's open terminal (the default level):
/// about how the job ran, so the answer keeps it in its details, not with the result.
pub const OPEN_TERMINAL_NOTE: &str =
    "parte dei comandi è girata nel terminale aperto del Mac, senza protezioni: «Rivedi o annulla» copre solo la cartella del progetto";

/// [`facts_lines`] of the runs that did not succeed: what the person must know before using the result.
pub fn failed_lines(facts: &[Value]) -> Vec<String> {
    let failed: Vec<Value> = facts.iter().filter(|f| get(f, "by").as_str() != Some("engine") && !py::truthy(get(f, "ok"))).cloned().collect();
    facts_lines(&failed)
}

/// One line per fact: what ran, its exit code (or yes/no), and the output excerpt when it failed or the
/// model ran it.
pub fn facts_lines(facts: &[Value]) -> Vec<String> {
    let mut lines = Vec::new();
    for fact in facts {
        // The model's line is said apart ([`reasoning_line`]): it is not something that ran.
        if get(fact, "by").as_str() == Some("engine") {
            continue;
        }
        let what = py::str_or_empty(get(fact, "what"));
        let ok = py::truthy(get(fact, "ok"));
        let excerpt = readable_excerpt(&py::str_or_empty(get(fact, "excerpt"))).replace('`', "'");
        let profile = what.split_whitespace().next().unwrap_or("");
        let target = what.split_whitespace().nth(1).unwrap_or("");
        let label = if get(fact, "by").as_str() == Some("host") {
            match profile {
                "existing_tests" => tr("i test che il progetto aveva già").to_string(),
                p if p.ends_with("_build") => tr("compila").to_string(),
                p if p.ends_with("_test") => tr("test del progetto").to_string(),
                p if p.ends_with("_check") => tr("controllo della sintassi").to_string(),
                p if p == CheckProfile::CheckWeb.as_str() => trf!("pagina {}, aperta nel browser", target),
                p if p == CheckProfile::CheckStaticFile.as_str() => trf!("file {}", target),
                p if p == CheckProfile::CheckMedia.as_str() => format!("ffprobe {target}"),
                _ => what.clone(),
            }
        } else {
            format!("`{}`", what.replace('`', "'"))
        };
        let outcome = match get(fact, "exit_code").as_i64() {
            Some(code) => trf!("uscita {}", code),
            None if ok => tr("sì").to_string(),
            None => tr("no").to_string(),
        };
        // A build that failed is said as the person reads it: «non compila» and the compiler's words
        // (coordinator, 2026-11-25: a job stopped at its cap delivered a main.rs with 5 rustc errors).
        if get(fact, "by").as_str() == Some("host") && profile.ends_with("_build") {
            lines.push(if ok { format!("- {}", tr("compila: sì")) } else { trf!("- non compila: «{}»", text::head(&excerpt, 200)) });
            continue;
        }
        let mut line = format!("- {label}: {outcome}");
        if !excerpt.is_empty() && (!ok || get(fact, "by").as_str() == Some("model")) {
            line.push_str(&trf!(" — «{}»", text::head(&excerpt, 160)));
        }
        lines.push(line);
        if profile == CheckProfile::CheckWeb.as_str() {
            for observation in fact_observations(facts, fact) {
                lines.push(format!("  - {observation}"));
            }
        }
    }
    lines
}

/// One page check's browser observations as plain one-line text; none when the host checked the same
/// page after the model did (the host's are the final ones).
fn fact_observations(facts: &[Value], fact: &Value) -> Vec<String> {
    let superseded = fact["by"] != "host" && facts.iter().any(|other| other["by"] == "host" && other["what"] == fact["what"]);
    if superseded {
        return Vec::new();
    }
    py::list(&fact["observations"]).iter().filter_map(Value::as_str).map(|observation| {
        let plain = serde_json::json!(text::split_ws(observation).join(" "));
        earendel_core::rea_contract::inert(&plain)
    }).collect()
}

/// The browser's final observations of the delivered pages (a flat colour, an undrawn canvas, console
/// and resource errors, A4 pages), each once: the answer lists them among its facts.
pub fn page_observations(facts: &[Value]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for fact in facts.iter().filter(|f| f["what"].as_str().is_some_and(|w| w.split_whitespace().next() == Some(CheckProfile::CheckWeb.as_str()))) {
        for observation in fact_observations(facts, fact) {
            if !out.contains(&observation) {
                out.push(observation);
            }
        }
    }
    out
}

/// A delivery's facts as the person reads them (founder decision 2026-11-25): what ran, its exit code
/// and a short excerpt; no verdict word. Nothing ran: said plainly.
/// The model and how much it thought, as the engine ran it (earendel_core::thinking): one line
/// for the delivery, or nothing when the engine did not say.
pub fn reasoning_line(facts: &[Value]) -> Option<String> {
    let fact = facts.iter().find(|f| get(f, "by").as_str() == Some("engine"))?;
    let level = earendel_core::thinking::name(get(fact, "level").as_str().unwrap_or(""), earendel_i18n::english());
    Some(trf!("Modello: {}, ragionamento: {}.", py::str_or_empty(get(fact, "model")), level))
}

pub fn facts_text(acceptance: &Value) -> String {
    let lines = facts_lines(py::list(get(acceptance, "facts")));
    let mut text = if lines.is_empty() {
        tr("Non l\u{2019}ho eseguito: durante il lavoro non è stato eseguito nessun comando, test o prova della pagina. Provalo e, se qualcosa non va, scrivimelo qui: continuo dallo stesso progetto.").to_string()
    } else {
        trf!("Ecco cosa è stato eseguito e cosa è uscito:\n\n{}\n\nProvalo e, se qualcosa non va, scrivimelo qui: continuo dallo stesso progetto.", lines.join("\n"))
    };
    let notes: Vec<String> = py::list(get(acceptance, "notes")).iter().map(|n| format!("- {}", py::str_of(n))).collect();
    if !notes.is_empty() {
        text.push_str(&trf!("\n\nDa guardare quando lo provi:\n{}", notes.join("\n")));
    }
    if let Some(line) = reasoning_line(py::list(get(acceptance, "facts"))) {
        text.push_str(&format!("\n\n{line}"));
    }
    text
}



#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// The delivery names the model and the level it thought at, apart from what ran.
    #[test]
    fn the_delivery_names_the_model_and_the_level_that_ran() {
        let acceptance = json!({"facts": [{"what": "reasoning", "by": "engine", "model": "Qwen3.6 35B-A3B", "level": "acceso", "tokens": null}]});
        let text = earendel_i18n::in_english(|| facts_text(&acceptance));
        assert!(text.contains("Model: Qwen3.6 35B-A3B, thinking: On."), "{text}");
        assert!(text.contains("did not run it") || text.contains("Non l"), "nothing ran is still said: {text}");
        let text = facts_text(&acceptance);
        assert!(text.contains("Modello: Qwen3.6 35B-A3B, ragionamento: Acceso."), "{text}");
    }

    /// Prova guidata 2026-11-27 (the pong): a failed run's excerpt was the start of a Python
    /// traceback («Traceback (most recent call last): File "<frozen runpy>"…») cut before its error,
    /// and «/bin/sh: /usr/bin/osascript: Operation not permitted» three times. The excerpt says the
    /// error a traceback ends with, and a message repeated over and over once.
    #[test]
    fn a_failed_runs_excerpt_says_its_error_once() {
        let trace = "Traceback (most recent call last): File \"<frozen runpy>\", line 198, in _run_module_as_main File \"<frozen runpy>\", line 88, in _run_code File \"/x/http/server.py\", line 1300, in test OSError: [Errno 1] Operation not permitted";
        assert_eq!(readable_excerpt(trace), "OSError: [Errno 1] Operation not permitted");
        let multi = "Traceback (most recent call last):\n  File \"main.py\", line 3, in <module>\n    run()\nValueError: bad port\n";
        assert_eq!(readable_excerpt(multi), "ValueError: bad port");
        let repeated = "/bin/sh: /usr/bin/osascript: Operation not permitted /bin/sh: /usr/bin/osascript: Operation not permitted /bin/sh: /usr/bin/osascript: Operation not permitted";
        assert_eq!(readable_excerpt(repeated), "/bin/sh: /usr/bin/osascript: Operation not permitted");
        let lines = "warning: x\nwarning: x\nerror: y";
        assert_eq!(readable_excerpt(lines), "warning: x\nerror: y");
        assert_eq!(readable_excerpt("AssertionError: 2 != 3"), "AssertionError: 2 != 3");
        let fact = facts_lines(&[json!({"what": "python3 -m http.server 52776", "by": "model", "ok": false, "exit_code": 7, "excerpt": trace})]);
        assert_eq!(fact, vec!["- `python3 -m http.server 52776`: uscita 7 — «OSError: [Errno 1] Operation not permitted»".to_string()]);
    }

    /// Founder decision 2026-11-25: no delivery carries a verdict word; what ran is listed as facts.
    #[test]
    fn a_delivery_says_what_ran_and_never_a_verdict() {
        let facts = json!({"state": "facts", "facts": [
            {"what": "python_check", "by": "host", "ok": true, "exit_code": 0, "excerpt": ""},
            {"what": "python_test", "by": "host", "ok": false, "exit_code": 1, "excerpt": "AssertionError: 2 != 3"},
            {"what": "python3 main.py 3", "by": "model", "ok": true, "exit_code": 0, "excerpt": "Ciao 3"}], "notes": ["main.py riconosce le parole con sole lettere ASCII"]});
        assert_eq!(headline("", &Value::Null, &facts).unwrap(), "Fatto.");
        let text = facts_text(&facts);
        let built = facts_lines(&[json!({"what": "rust_build main.rs", "by": "host", "ok": false, "exit_code": 1, "excerpt": "error[E0425]: cannot find value `game`"})]);
        assert_eq!(built, vec!["- non compila: «error[E0425]: cannot find value 'game'»".to_string()]);
        for line in ["- controllo della sintassi: uscita 0", "- test del progetto: uscita 1 — «AssertionError: 2 != 3»", "- `python3 main.py 3`: uscita 0 — «Ciao 3»",
                     "Da guardare quando lo provi:\n- main.py riconosce"] {
            assert!(text.contains(line), "{line}\n{text}");
        }
        for state in [json!({"state": "facts", "facts": []}), json!({"state": "observed_pass"}), json!({"state": "reserved", "reason": "not_matched"}), json!({})] {
            let first = headline("build e test superati", &Value::Null, &state).unwrap();
            assert!(!first.contains("verificat") && !first.contains("riserve"), "{first}");
            assert!(!labelled_verified(&json!({"ok": true, "acceptance": state})));
        }
        assert!(facts_text(&json!({"state": "facts", "facts": []})).starts_with("Non l\u{2019}ho eseguito"));
        assert!(headline("", &json!("Il totale ignora le righe vuote."), &json!({})).unwrap().contains("Rileggendo il codice ho notato: Il totale ignora le righe vuote."));
        assert!(headline("", &json!(["x"]), &json!({})).is_err());
    }

    #[test]
    fn a_job_that_changed_nothing_or_only_ran_says_so() {
        assert!(headline("", &Value::Null, &json!({"state": "no_changes"})).unwrap().starts_with("Nessuna modifica"));
        assert!(headline("", &Value::Null, &json!({"state": "run_only"})).unwrap().starts_with("Solo esecuzione"));
        assert!(headline("", &Value::Null, &json!({"state": "run_only", "changed": true})).unwrap().contains("ha cambiato file"));
    }

    #[test]
    fn claims_of_success_are_left_out_of_arc_s_summary() {
        let kept = without_verified_claims("Ho scritto main.py. Tutto funziona correttamente. I test passano.");
        assert_eq!(kept, "Ho scritto main.py. I test passano.");
        assert!(never_ran(&json!({"state": "facts"})));
    }

    /// Live 2026-11-30 (R7, the Node service): «… life-cycle test. Verified: … a live `node main.js`
    /// confirmed …» was saved as «… life-cycle test.js` confirmed …»: the dot of `main.js` ended a sentence.
    #[test]
    fn a_claim_is_left_out_as_a_whole_sentence_never_at_a_file_name_s_dot() {
        let summary = "Jest tests call the real routes, including a life-cycle test. Verified: npm test passes (13/13), \
                       and curl against a live `node main.js` confirmed add/lend/list/return. No persistence was implemented.";
        assert_eq!(without_verified_claims(summary), "Jest tests call the real routes, including a life-cycle test. No persistence was implemented.");
        // A labelled line goes whole, whatever its sentences say.
        let labelled = "Wrote app.py.\nVerified: ran it. Output was right.\nRun with python3 app.py.";
        assert_eq!(without_verified_claims(labelled), "Wrote app.py.\nRun with python3 app.py.");
    }
}
