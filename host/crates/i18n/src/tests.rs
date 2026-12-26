use super::*;
use std::collections::HashSet;
use std::path::Path;

fn forced<T>(english: bool, f: impl FnOnce() -> T) -> T {
    FORCED.with(|c| c.set(Some(english)));
    let out = f();
    FORCED.with(|c| c.set(None));
    out
}

#[test]
fn the_step_plan_uses_the_same_job_terminology_as_its_actions() {
    assert_eq!(english_of("Tiene aggiornata la lista dei passi del lavoro."), Some("Keeps the list of job steps up to date."));
}

#[test]
fn only_it_and_en_count() {
    assert_eq!(parse("en\n"), Some(true));
    assert_eq!(parse("it"), Some(false));
    assert_eq!(parse("de"), None);
    assert_eq!(parse(""), None);
}

#[test]
fn render_fills_values_in_order_by_number_and_with_precision() {
    let (a, b, x) = ("a", 7, 2.345_f64);
    assert_eq!(render("{} and {}", &[&a, &b]), "a and 7");
    assert_eq!(render("{1} before {0}", &[&a, &b]), "7 before a");
    assert_eq!(render("{:.1} s, {{literal}}", &[&x]), "2.3 s, {literal}");
    assert_eq!(render("{0:.2}/{0}", &[&x]), "2.35/2.345");
    assert_eq!(render("missing {}", &[]), "missing {}");
    assert_eq!(render("accents «è» {}", &[&"ok"]), "accents «è» ok");
}

#[test]
fn italian_is_byte_identical_and_english_comes_from_the_table() {
    let key = "Richiesta annullata.";
    assert_eq!(forced(false, || tr(key)), key);
    assert_eq!(forced(true, || tr(key)), "Request cancelled.");
    assert_eq!(forced(true, || tr("Un testo che nessuno traduce.")), "Un testo che nessuno traduce.");
    let (shown, state, seconds) = ("ls", "uscita 1", 1.25_f64);
    let italian = format!("Il comando `{}` non è riuscito ({}, {:.1} s). Nessun file è stato pubblicato.", shown, state, seconds);
    assert_eq!(forced(false, || trf!("Il comando `{}` non è riuscito ({}, {:.1} s). Nessun file è stato pubblicato.", shown, state, seconds)), italian);
    assert_eq!(
        forced(true, || trf!("Il comando `{}` non è riuscito ({}, {:.1} s). Nessun file è stato pubblicato.", shown, state, seconds)),
        "The command `ls` failed (uscita 1, 1.2 s). No file was published."
    );
}

#[test]
fn the_answer_language_line_is_the_chat_filters_and_only_in_english() {
    assert_eq!(forced(false, answer_language_line), "");
    assert_eq!(forced(false, answer_language_line_en), "");
    let filter = std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../scripts/context_budget.py")).unwrap();
    let line = forced(true, answer_language_line);
    assert!(filter.contains(&format!("LANGUAGE_LINES = {{\"en\": \"{line}\"}}")), "scripts/context_budget.py says another line");
    assert!(forced(true, answer_language_line_en).ends_with("answer in English."));
}

#[test]
fn a_process_that_did_not_install_it_stays_italian() {
    if std::env::var("EARENDEL_LANGUAGE").is_err() {
        assert!(!english());
        assert_eq!(pick("Richiesta annullata.", "Request cancelled."), "Richiesta annullata.");
    }
}

/// Every server that writes texts for the person follows the app's choice. The engine is its own
/// process: without this its cloud, memory and fallback notes stayed Italian in English (live
/// test final27z, 2026-11-03).
#[test]
fn every_server_that_writes_for_the_person_installs_the_language() {
    let crates = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    for bin in ["host/src/bin/earendel-host.rs", "engine/src/bin/earendel-engine.rs"] {
        let src = std::fs::read_to_string(crates.join(bin)).unwrap();
        assert!(src.contains("language::install();") || src.contains("earendel_i18n::install();"), "{bin} does not call install()");
    }
}

// ------------------------------------------------------------------ the guard over the sources

/// One string literal in a source file: where it is and its decoded value.
struct Lit {
    start: usize,
    end: usize,
    value: String,
}

fn decode(body: &str) -> String {
    let mut out = String::new();
    let mut it = body.chars().peekable();
    while let Some(c) = it.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match it.next() {
            Some('n') => out.push('\n'),
            Some('t') => out.push('\t'),
            Some('r') => out.push('\r'),
            Some('0') => out.push('\0'),
            Some('\\') => out.push('\\'),
            Some('"') => out.push('"'),
            Some('\'') => out.push('\''),
            Some('x') => {
                let hex: String = (0..2).filter_map(|_| it.next()).collect();
                out.push(u8::from_str_radix(&hex, 16).map(char::from).unwrap_or('?'));
            }
            Some('u') => {
                it.next();
                let hex: String = it.by_ref().take_while(|c| *c != '}').collect();
                out.push(u32::from_str_radix(&hex, 16).ok().and_then(char::from_u32).unwrap_or('?'));
            }
            Some('\n') => {
                while it.peek().is_some_and(|c| c.is_whitespace()) {
                    it.next();
                }
            }
            Some(other) => out.push(other),
            None => {}
        }
    }
    out
}

/// Every string literal outside comments, in order.
fn literals(src: &str) -> Vec<Lit> {
    let b = src.as_bytes();
    let (mut i, mut out) = (0, Vec::new());
    while i < b.len() {
        if src[i..].starts_with("//") {
            i = src[i..].find('\n').map_or(b.len(), |j| i + j);
            continue;
        }
        if src[i..].starts_with("/*") {
            i = src[i..].find("*/").map_or(b.len(), |j| i + j + 2);
            continue;
        }
        let ident_before = i > 0 && (b[i - 1].is_ascii_alphanumeric() || b[i - 1] == b'_');
        if b[i] == b'\'' {
            // A char literal ('"' included) or a lifetime.
            let rest = &src[i + 1..];
            let mut cs = rest.char_indices();
            match cs.next() {
                Some((_, '\\')) => {
                    i += 1 + rest.find('\'').map_or(1, |j| if j == 0 { 2 } else { j + 1 });
                    if rest.starts_with("\\'") {
                        i += 1;
                    }
                }
                Some((_, ch)) if rest[ch.len_utf8()..].starts_with('\'') => i += 2 + ch.len_utf8(),
                _ => i += 1,
            }
            continue;
        }
        if !ident_before && (src[i..].starts_with("r\"") || src[i..].starts_with("r#")) {
            let hashes = src[i + 1..].bytes().take_while(|c| *c == b'#').count();
            if src[i + 1 + hashes..].starts_with('"') {
                let open = i + 2 + hashes;
                let close = format!("\"{}", "#".repeat(hashes));
                let end = src[open..].find(&close).map_or(b.len(), |j| open + j);
                out.push(Lit { start: i, end: end + close.len(), value: src[open..end].to_string() });
                i = end + close.len();
                continue;
            }
        }
        if b[i] == b'"' {
            let mut j = i + 1;
            while j < b.len() && b[j] != b'"' {
                j += if b[j] == b'\\' { 2 } else { 1 };
            }
            out.push(Lit { start: i, end: j + 1, value: decode(&src[i + 1..j]) });
            i = j + 1;
            continue;
        }
        i += 1;
    }
    out
}

/// A crate source without its inline `#[cfg(test)] mod … { … }` blocks (a `mod tests;` file is
/// skipped by name).
fn product_code(src: &str) -> String {
    let lits = literals(src);
    let mut out = String::new();
    let mut at = 0;
    while let Some(j) = src[at..].find("#[cfg(test)]") {
        let start = at + j;
        let after = &src[start + 12..];
        let head = after.trim_start();
        let is_mod = head.starts_with("mod ") || head.starts_with("pub mod ") || head.starts_with("pub(crate) mod ");
        let open = after.find(['{', ';']).map(|k| start + 12 + k);
        match open {
            Some(o) if is_mod && src.as_bytes()[o] == b'{' => {
                let mut depth = 0;
                let mut i = o;
                while i < src.len() {
                    if let Some(l) = lits.iter().find(|l| l.start == i) {
                        i = l.end;
                        continue;
                    }
                    match src.as_bytes()[i] {
                        b'{' => depth += 1,
                        b'}' => {
                            depth -= 1;
                            if depth == 0 {
                                break;
                            }
                        }
                        _ => {}
                    }
                    i += 1;
                }
                out.push_str(&src[at..start]);
                at = (i + 1).min(src.len());
            }
            _ => {
                out.push_str(&src[at..start + 12]);
                at = start + 12;
            }
        }
    }
    out.push_str(&src[at..]);
    out
}

struct Source {
    path: String,
    code: String,
}

fn sources() -> Vec<Source> {
    fn walk(dir: &Path, out: &mut Vec<std::path::PathBuf>) {
        for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let p = entry.path();
            if p.is_dir() {
                if p.file_name().is_some_and(|n| n != "tests") {
                    walk(&p, out);
                }
            } else if p.extension().is_some_and(|e| e == "rs") {
                out.push(p);
            }
        }
    }
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().to_path_buf();
    let mut files = Vec::new();
    for entry in std::fs::read_dir(&crates).unwrap().flatten() {
        if entry.file_name() != "i18n" {
            walk(&entry.path().join("src"), &mut files);
        }
    }
    files.sort();
    files
        .into_iter()
        .filter(|p| {
            let name = p.file_name().unwrap().to_string_lossy();
            name != "tests.rs" && !name.ends_with("_tests.rs")
        })
        .map(|p| {
            let rel = p.strip_prefix(&crates).unwrap().to_string_lossy().into_owned();
            let code = product_code(&std::fs::read_to_string(&p).unwrap());
            Source { path: rel, code }
        })
        .collect()
}

/// Tables whose texts are handed to `tr` by value: (file, NAME, stride). Stride 1: every literal
/// of `const NAME` (`[&str; N]`, or tuples with one text each); 2: the second of each pair; 0: the
/// title and description of each `entry(id, group, title, description)` call in it.
const TABLES: &[(&str, &str, usize)] = &[
    ("job/src/developer_checker.rs", "REASONS", 2),
    ("host/src/routines/schedule.rs", "DAY_NAMES", 1),
    ("host/src/capabilities.rs", "GROUPS", 1),
    ("host/src/capabilities.rs", "ENTRIES", 0),
    ("host/src/connectors.rs", "DESCRIPTIONS", 2),
    ("host/src/connectors.rs", "TITLES", 2),
    ("host/src/external/acp.rs", "STEPS", 1),
    ("setup/src/setup_runner.rs", "SETUP_LINES", 1),
];

/// A key handed to `tr` / `trf!` and where.
struct Use {
    path: String,
    key: String,
    formatted: bool,
}

fn uses(sources: &[Source]) -> (Vec<Use>, Vec<String>) {
    // Every `const NAME: &str = "…";` by name, for `tr(NAME)`.
    let mut consts: Vec<(String, String, String)> = Vec::new(); // (path, name, value)
    for s in sources {
        let lits = literals(&s.code);
        let mut at = 0;
        while let Some(j) = s.code[at..].find("const ") {
            let start = at + j + 6;
            at = start;
            let rest = &s.code[start..];
            let Some(colon) = rest.find(':') else { break };
            let name = rest[..colon].trim();
            if !name.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_') || name.is_empty() {
                continue;
            }
            let after = rest[colon + 1..].trim_start();
            if !after.starts_with("&str") && !after.starts_with("&'static str") {
                continue;
            }
            let Some(eq) = rest.find('=') else { continue };
            let value_at = start + eq + 1;
            if let Some(lit) = lits.iter().find(|l| l.start >= value_at && s.code[value_at..l.start].trim().is_empty()) {
                consts.push((s.path.clone(), name.to_string(), lit.value.clone()));
            }
        }
    }
    let mut found = Vec::new();
    let mut problems = Vec::new();
    for (path, name, stride) in TABLES {
        let Some(s) = sources.iter().find(|s| s.path == *path) else {
            problems.push(format!("TABLES lists a missing file {path}"));
            continue;
        };
        let Some(start) = s.code.find(&format!("const {name}")) else {
            problems.push(format!("{path}: no const {name}"));
            continue;
        };
        let end = start + s.code[start..].find("];").unwrap_or(0);
        let values: Vec<_> = literals(&s.code).into_iter().filter(|l| l.start > start && l.end <= end).collect();
        if *stride == 0 {
            // `entry(id, group, title, description)` calls: the title and the description.
            let mut at = start;
            while let Some(j) = s.code[at..end].find("entry(") {
                at += j + 6;
                for lit in values.iter().filter(|l| l.start >= at).skip(1).take(2) {
                    found.push(Use { path: s.path.clone(), key: lit.value.clone(), formatted: false });
                }
            }
            continue;
        }
        for group in values.chunks(*stride) {
            if let Some(value) = group.last().filter(|_| group.len() == *stride) {
                found.push(Use { path: s.path.clone(), key: value.value.clone(), formatted: false });
            }
        }
    }
    for s in sources {
        let lits = literals(&s.code);
        for (pat, formatted) in [("tr(", false), ("trf!(", true)] {
            let mut at = 0;
            while let Some(j) = s.code[at..].find(pat) {
                let call = at + j;
                at = call + pat.len();
                let before = s.code[..call].chars().next_back();
                if before.is_some_and(|c| c.is_alphanumeric() || c == '_' || c == '.') {
                    continue;
                }
                if lits.iter().any(|l| l.start < call && call < l.end) {
                    continue;
                }
                let arg_at = call + pat.len();
                let arg = s.code[arg_at..].trim_start();
                if arg.starts_with('"') || arg.starts_with("r\"") || arg.starts_with("r#") {
                    let lit = lits.iter().find(|l| l.start >= arg_at).unwrap();
                    found.push(Use { path: s.path.clone(), key: lit.value.clone(), formatted });
                    continue;
                }
                let name: String = arg.chars().take_while(|c| c.is_alphanumeric() || *c == '_' || *c == ':').collect();
                let name = name.rsplit("::").next().unwrap_or("").to_string();
                if formatted || name.is_empty() || !name.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_') {
                    let from_table = !formatted && TABLES.iter().any(|(p, _, _)| *p == s.path);
                    if !from_table && !(pat == "tr(" && arg.starts_with(')')) && !s.code[..call].ends_with("fn ") {
                        problems.push(format!("{}: tr/trf! needs a literal or a &str const, got `{}`", s.path, &arg[..arg.len().min(40)]));
                    }
                    continue;
                }
                if TABLES.iter().any(|(p, n, _)| *p == s.path && *n == name) {
                    continue;
                }
                // The const of this file, else every const of that name (an import is not resolved).
                let candidates: Vec<_> = {
                    let same_file: Vec<_> = consts.iter().filter(|c| c.0 == s.path && c.1 == name).collect();
                    if same_file.is_empty() {
                        consts.iter().filter(|c| c.1 == name).collect()
                    } else {
                        same_file
                    }
                };
                if candidates.is_empty() {
                    problems.push(format!("{}: tr({name}): no &str const of that name", s.path));
                }
                for c in candidates {
                    found.push(Use { path: s.path.clone(), key: c.2.clone(), formatted: false });
                }
            }
        }
    }
    (found, problems)
}

/// The `{…}` placeholders of a template, `{{`/`}}` excluded.
fn placeholders(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = text.replace("{{", "").replace("}}", "");
    while let Some(i) = rest.find('{') {
        let Some(j) = rest[i..].find('}') else { break };
        out.push(rest[i + 1..i + j].to_string());
        rest = rest[i + j + 1..].to_string();
    }
    out
}

fn same_values(key: &str, english: &str, formatted: bool) -> Result<(), String> {
    fn arguments(text: &str, formatted: bool) -> Result<Vec<String>, String> {
        let mut values = placeholders(text);
        if formatted {
            let mut next = 0usize;
            let mut used = HashSet::new();
            for value in &mut values {
                let (index, precision) = value.split_once(':').unwrap_or((value, ""));
                let at = if index.is_empty() {
                    next += 1;
                    next - 1
                } else {
                    index.parse::<usize>().map_err(|_| format!("trf! uses a named argument {{{value}}}"))?
                };
                used.insert(at);
                *value = format!("{at}:{precision}");
            }
            if used.iter().any(|&index| index >= used.len()) {
                return Err(format!("trf! skips an argument: {used:?}"));
            }
        }
        values.sort();
        Ok(values)
    }
    let (it, en) = (arguments(key, formatted)?, arguments(english, formatted)?);
    if it != en {
        return Err(format!("placeholders differ: {it:?} vs {en:?}"));
    }
    Ok(())
}

#[test]
fn translations_preserve_precision_repetition_and_argument_indices() {
    assert!(same_values("{} {:.1}", "{1:.1} {0}", true).is_ok());
    assert!(same_values("{2}", "{2}", true).is_err());
    assert!(same_values("{} {:.1}", "{0} {1:.2}", true).is_err());
    assert!(same_values("{0} {0} {1}", "{0} {1}", true).is_err());
    assert!(same_values("{count} {count}", "{count}", false).is_err());
}

#[test]
fn every_text_has_english() {
    let sources = sources();
    let (uses, mut problems) = uses(&sources);
    assert!(uses.len() > 50, "the scan found only {} texts: is it reading host/crates?", uses.len());
    for u in &uses {
        match english_of(&u.key) {
            None => problems.push(format!("{}: no English for {:?}", u.path, u.key)),
            Some(en) => {
                if let Err(why) = same_values(&u.key, en, u.formatted) {
                    problems.push(format!("{}: {:?}: {why}", u.path, u.key));
                }
                if en.trim().is_empty() {
                    problems.push(format!("{}: empty English for {:?}", u.path, u.key));
                }
            }
        }
    }
    assert!(problems.is_empty(), "{} texts without a valid English:\n{}", problems.len(), problems.join("\n"));
}

#[test]
fn the_table_has_no_duplicate_or_unused_entry() {
    let mut seen = HashSet::new();
    let duplicates: Vec<_> = en::EN.iter().filter(|(k, _)| !seen.insert(*k)).map(|(k, _)| *k).collect();
    assert!(duplicates.is_empty(), "duplicate keys: {duplicates:?}");
    let (uses, _) = uses(&sources());
    let used: HashSet<_> = uses.iter().map(|u| u.key.as_str()).collect();
    let unused: Vec<_> = en::EN.iter().map(|(k, _)| *k).filter(|k| !used.contains(k)).collect();
    assert!(unused.is_empty(), "entries no code uses any more:\n{}", unused.join("\n"));
}

/// (file, literal prefix) of Italian literals in shipped files that stay Italian on purpose.
const KEEP: &[(&str, &str)] = &[
    // The lead before the person's own prompt, in the language of the chat's message (`english`), both side by side.
    ("host/src/chat_v1/context.rs", "Le istruzioni della persona per questa chat."),
    // The presentation's memory lines, greeting and the model's greeting prompt in the language the
    // person picked in it (`english`), both side by side: not the app's language, which may differ.
    ("chat/src/service.rs", "Di me e di Earendel: "),
    ("chat/src/service.rs", "I miei progetti sono in "),
    ("chat/src/service.rs", "Piacere di conoscerti."),
    ("chat/src/service.rs", "Piacere, {name}."),
    ("chat/src/service.rs", "la persona"),
    ("chat/src/service.rs", "Sei Arc, l’assistente di Earendel."),
    // Code and data another program reads, not text (Python source, «del» is a keyword).
    ("host/src/connectors/desktop.rs", "import sys\n"),
    ("host/src/literal_input.rs", "\nfunction earendelLiteralCandidate"),
    // The model's English opening, cut when a rule family is off (job/src/harness_rules.rs): «one call per place».
    ("job/src/harness_rules.rs", "\n   A file the project had before this job"),
    // Words matched in the person's question.
    ("chat_tools/src/context.rs", "gli è sono era che quale"),
    ("core/src/calculator.rs", "moltiplicato per"),
    ("core/src/calculator.rs", "diviso per"),
    // Today's line for the chat's model, its Italian and its English side by side (`english`).
    ("host/src/chat_v1/context.rs", "Oggi è {wname}"),
    // Notes the model reads, in English in both languages as context_budget.py wrote them.
    ("chat_tools/src/context.rs", "<earendel>Exact figures computed by Earendel"),
    // A thinking level carries its Italian and its English side by side (`it`/`en`, `hint_it`/`hint_en`).
    ("core/src/thinking.rs", "pensa quanto gli serve"),
    ("core/src/thinking.rs", "ragiona di più"),
    ("core/src/thinking.rs", "il suo predefinito"),
    ("core/src/thinking.rs", "ragiona più a lungo"),
    // The chat's suggestions for an Italian browser; english_prompts() writes the English ones beside them.
    ("setup/src/pin_chat_models.rs", "Riassumi in poche frasi"),
    ("setup/src/pin_chat_models.rs", "e dimmi solo il punto"),
    ("setup/src/pin_chat_models.rs", "Cerca sul web e dimmi"),
    ("setup/src/pin_chat_models.rs", "Fammi una nota"),
    ("setup/src/pin_chat_models.rs", "Crea una nota breve"),
    // `earendel-setup installer-io` is not run by the app (the offline installer is a design,
    // docs/offline/installer.md); its port keeps the script's Italian.
    ("setup/src/installer_io.rs", "Il volume montato"),
    ("setup/src/installer_io.rs", "File di installazione già scaricato."),
    ("setup/src/installer_io.rs", "Verifico e apro il pacchetto."),
    ("setup/src/installer_io.rs", "Il file viene riutilizzato."),
    ("setup/src/installer_io.rs", "Il server ha restituito"),
    ("setup/src/installer_io.rs", "Download incompleto."),
    ("setup/src/installer_io.rs", "Apro il pacchetto di installazione."),
    ("setup/src/installer_io.rs", "Comando di installazione sconosciuto"),
    // The delivery check's own probe requests and expected answers (earendel-verify): input data, the
    // Italian answers are what they check.
    ("verify/src/delivery.rs", ""),
    // English with «per»: what a model reads.
    ("sandbox/src/web.rs", "{} steps, at most"),
    ("tables/src/lib.rs", " (one row per <{e}>;"),
    // REA phase lines: keys of rea_job/texts.json `phases`, their English in texts_en.json (t_phase).
    ("job/src/rea_job.rs", "Analisi statica: "),
    // English with «per»/«con»: what the job's model reads.
    ("job/src/developer_builder.rs", "Build them at the same time:"),
    ("job/src/tool_loop/tool_policy.rs", "{which}: not in its official registry"),
    ("job/src/tool_loop/commands.rs", "Install libraries with the install_package tool"),
    ("job/src/tool_loop/inputs.rs", "{head}; read_file shows it as text"),
    ("job/src/tool_loop/tool_policy.rs", ", one list per Python"),
    // Words matched in a check's or the person's own sentence (Italian and English alike).
    ("job/src/tool_loop.rs", "(?i)\\bcon\\s+"),
    // The routine's mark is the same in both languages: «(Routine «name» …)».
    ("host/src/routines/service.rs", "(Routine «"),
    // English with «per»: protocol errors another program reads.
    ("host/src/external/mcp_http.rs", "one JSON-RPC message per request"),
    // A self-check's own sample answers and request (task_loop/check.rs, earendel-tables-check): input
    // data the check feeds itself, never shown.
    ("host/src/task_loop/check.rs", "Il casco"),
    ("host/src/task_loop/check.rs", "Adesso cerco le informazioni"),
    ("host/src/task_loop/check.rs", "<think>"),
    ("host/src/bin/earendel-tables-check.rs", "analizza il file"),
    // Words and phrases matched in the person's own messages (Italian and English alike).
    ("host/src/chat_agent.rs", "niente codice"),
    ("host/src/chat_agent.rs", "nessun programma"),
    ("host/src/chat_agent.rs", "non scrivere "),
    ("host/src/chat_agent.rs", "versione più recente"),
    ("host/src/chat_agent.rs", "uscita più recente"),
    ("host/src/chat_agent.rs", "non funziona"),
    ("host/src/chat_agent.rs", "non va"),
    ("host/src/chat_agent.rs", "non parte"),
    ("host/src/chat_agent.rs", "non compila"),
    ("host/src/chat_agent.rs", "non si "),
    ("host/src/chat_agent.rs", "fai che"),
    ("host/src/chat_agent.rs", "fa che"),
    ("host/src/chat_agent.rs", "invece di"),
    ("host/src/chat_agent.rs", "come lo"),
    ("host/src/chat_agent.rs", "che ne dici di"),
    ("host/src/chat_agent.rs", "per favore"),
    ("host/src/chat_agent.rs", "ho bisogno"),
    ("host/src/chat_agent.rs", "con calma"),
    ("host/src/chat_agent.rs", "in una "),
    ("host/src/chat_agent.rs", "solo il numero"),
    ("host/src/chat_agent.rs", "che stampa"),
    ("host/src/chat_agent.rs", "che restituisce"),
    ("host/src/chat_agent.rs", "che output"),
    // A request to resume interrupted work (chat_agent::resume_request), matched whole.
    ("host/src/chat_agent.rs", "puoi "),
    ("host/src/chat_agent.rs", " per favore"),
    ("host/src/chat_agent.rs", "completa il lavoro"),
    ("host/src/chat_agent.rs", "continua il progetto"),
    ("host/src/lessons.rs", "ancora niente"),
    ("host/src/lessons.rs", "non va"),
    ("host/src/lessons.rs", "non funziona"),
    ("host/src/lessons.rs", "non c'è "),
    ("host/src/lessons.rs", "non male"),
    ("host/src/task_loop/services.rs", "(?:puoi\\s+|per favore"),
    ("host/src/task_loop/services.rs", "(?:(?:ok|s[iì]|bene)"),
    // English notes to the model with «» or «per» (no Italian sentence in them).
    ("host/src/task_loop/completion.rs", "<earendel>Arc Heavy is working"),
    ("engine/src/facade.rs", "Not read: this answer already read"),
    // Patterns matched in the person's own words (Italian and English alike).
    ("core/src/reasoning.rs", "(?i)(?:nel documento|nel file"),
    ("host/src/developer_runtime.rs", "(?:puoi\\s+|per favore"),
    ("host/src/developer_runtime.rs", "(?:(?:ok|s[iì]|bene)"),
    ("host/src/developer_runtime.rs", "più agenti"),
    // Project decisions are parsed in the language the user typed, regardless
    // of UI locale. These are input markers and a character class, never UI.
    ("chat/src/service/project_memory/recall.rs", "abbiamo deciso che "),
    ("chat/src/service/project_memory/recall.rs", "ho deciso che "),
    ("chat/src/service/project_memory/recall.rs", "decisione di progetto: "),
    ("chat/src/service/project_memory/recall.rs", " àèéìòùÀÈÉÌÒÙ'’"),
    ("chat/src/service/project_memory/recall.rs", "non usiamo più "),
    ("chat/src/service/project_memory/recall.rs", "non usiamo "),
    ("chat/src/service/project_memory/recall.rs", "ho scelto "),
    ("chat/src/service/project_memory/recall.rs", "ho deciso di usare "),
    ("chat/src/service/project_memory/recall.rs", "abbiamo deciso di usare "),
    ("host/src/personal_memory.rs", "salva in memoria che "),
    ("host/src/personal_memory.rs", "aggiungi alla memoria che "),
    ("host/src/personal_memory.rs", "ricorda di me che "),
    ("host/src/personal_memory.rs", "ricordati di me che "),
    ("host/src/personal_memory.rs", "ricorda che "),
    ("host/src/personal_memory.rs", "ricordati che "),
    ("host/src/personal_memory.rs", "tieni a mente che "),
    ("host/src/personal_memory.rs", "per favore"),
    ("host/src/personal_memory.rs", "per piacere"),
    // Matched in the engine's own download error texts (network_failure), never shown on their own.
    ("engine/src/facade.rs", " non raggiungibile ("),
    // Logs (engine.log, stderr) and Python-compatible exception texts.
    ("host/src/personal_memory.rs", "[earendel] memoria:"),
    ("host/src/developer_runtime/owned.rs", "cannot unpack non-iterable"),
    ("engine/src/policy.rs", "{} was waiting for memory"),
    // facade.rs `network_failure`: matches the download error the pull writes (its own text is
    // translated where it is written); never shown.
    ("engine/src/facade.rs", " non raggiungibile ("),
    ("host/src/at_references.rs", "checked non-empty"),
    ("host/src/task_loop/handle.rs", "passo {round} di {limit}"),
    ("host/src/task_loop/handle.rs", "verifiche totali concluse"),
    ("host/src/task_loop/handle.rs", "Ultimo dato dal modello"),
    ("host/src/task_loop/handle.rs", "Arc legge il documento: {} di {} token"),
    ("host/src/task_loop/handle.rs", "Arc sta finendo un passo del lavoro nella chat {chat}, poi risponde qui"),
];

/// Whether the literal at `at` is inside `const NAME … ;` and the file also has `const NAME_EN`.
fn has_english_twin(code: &str, at: usize) -> bool {
    let Some(start) = code[..at].rfind("const ") else { return false };
    let name: String = code[start + 6..].chars().take_while(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || *c == '_').collect();
    if name.is_empty() {
        return false;
    }
    // The declaration ends at the first `;` outside a literal after its `=` (a `[T; N]` type has one before).
    let lits = literals(code);
    let Some(eq) = code[start..].find('=') else { return false };
    let mut i = start + eq;
    while i < code.len() {
        if let Some(l) = lits.iter().find(|l| l.start == i) {
            i = l.end;
            continue;
        }
        if code.as_bytes()[i] == b';' {
            break;
        }
        i += 1;
    }
    // `NAME_EN` itself is the English twin.
    at < i && (name.ends_with("_EN") || code.contains(&format!("const {name}_EN:")) || code.contains(&format!("static {name}_EN:")))
}

/// A regular expression matched in the person's words (Italian and English alike), not a text anyone reads.
fn pattern(text: &str) -> bool {
    ["(?:", "(?i)", "(?!", "(?=", "(?P<", "\\b", "\\s", "\\w", "[^"].iter().any(|p| text.contains(p))
}

fn italian_looking(text: &str) -> bool {
    const WORDS: &[&str] = &[
        "il", "lo", "la", "le", "gli", "non", "di", "per", "che", "una", "uno", "del", "della", "nel", "con", "sono", "ho",
        "questo", "questa", "puoi", "ancora", "niente", "nessun", "nessuna", "errore", "richiesta", "risposta",
    ];
    if !text.contains(' ') || text.len() < 4 {
        return false;
    }
    // Words, `{…}` values left out: a format with no word of three letters («{}. «{}» id: {}») is not a text.
    let mut bare = String::new();
    let mut rest = text;
    while let Some(i) = rest.find('{') {
        bare.push_str(&rest[..i]);
        match rest[i..].find('}') {
            Some(j) if !rest[i..i + j].contains(char::is_whitespace) => rest = &rest[i + j + 1..],
            _ => {
                bare.push('{');
                rest = &rest[i + 1..];
            }
        }
    }
    bare.push_str(rest);
    // «non-empty» is one English word, not «non».
    let words: Vec<&str> = bare.split(|c: char| !c.is_alphabetic() && c != '-').filter(|w| !w.is_empty()).collect();
    if !words.iter().any(|w| w.chars().filter(|c| c.is_alphabetic()).count() >= 3) {
        return false;
    }
    // Guillemets alone are no sign in an English sentence (the host quotes with «» in both languages).
    const ENGLISH: &[&str] = &["the", "is", "are", "was", "were", "and", "with", "when", "what", "this", "that", "you", "your", "not"];
    let english = words.iter().any(|w| ENGLISH.contains(&w.to_lowercase().as_str()));
    text.chars().any(|c| "àèéìòùÈ".contains(c))
        || (!english && text.chars().any(|c| "«»".contains(c)))
        || words.iter().any(|w| WORDS.contains(&w.to_lowercase().as_str()))
}

/// Files whose Italian the native app translates where it shows it, guarded by tests/test_i18n.py
/// instead: the setup window's lines (SetupModel.swift `setupText`, i18n_strings.SETUP_RUST) and the
/// models' catalog and cloud price lines (`catalogText`, i18n_strings.catalog_keys).
const APP_TRANSLATES: &[&str] = &[
    "setup/src/prepare_models.rs",
    "engine/src/pull.rs",
    "engine/src/downloads.rs",
    "engine/src/offers.rs",
    "engine/src/cloud/prices.rs",
    // earendel-setup backup and docker-chats: SetupModel.swift `setupLine`/`setupPatterns` translate
    // their lines (the app also reads them to decide what to show, so they stay as written).
    "setup/src/native_backup.rs",
    "setup/src/docker_chats.rs",
    "setup/src/session.rs",
];

/// Modules compiled only for tests (`#[cfg(test)] mod x;` in their parent): they never ship.
const TEST_ONLY: &[&str] = &["host/src/chat_agent/routing_corpus.rs", "data/src/hooks.rs", "setup/src/testing.rs"];

/// The resume recognizer compares user input in both languages. The same words anywhere
/// else still need a translation when they are displayed.
fn resume_input(path: &str, code: &str, literal: &Lit) -> bool {
    if path != "host/src/chat_agent.rs"
        || !matches!(literal.value.as_str(), "puoi " | " per favore" | "completa il lavoro" | "continua il progetto")
    {
        return false;
    }
    code[..literal.start].rsplit_once("\nfn resume_request(").is_some_and(|(_, body)| !body.contains("\n}"))
}

/// A greeting stripped from the user's request is input, never a UI string.
/// Keep checking the same words everywhere else, including in this function.
fn project_input(path: &str, code: &str, literal: &Lit) -> bool {
    let before = &code[..literal.start];
    path == "host/src/chat_v1/runner.rs" && literal.value == "per favore"
        && before.ends_with("lower.strip_prefix(")
        && before.rsplit_once("\nfn new_web_project(").is_some_and(|(_, body)| !body.contains("\n}"))
}

#[test]
fn the_web_project_prefix_is_input_only_at_the_match_site() {
    let code = "\nfn new_web_project() { lower.strip_prefix(\"per favore\"); display(\"per favore\");\n}\nfn other() { lower.strip_prefix(\"per favore\");\n}";
    let words = literals(code);
    let path = "host/src/chat_v1/runner.rs";
    assert!(project_input(path, code, &words[0]));
    assert!(!project_input(path, code, &words[1]));
    assert!(!project_input(path, code, &words[2]));
    assert!(!project_input("host/src/other.rs", code, &words[0]));
}

#[test]
fn only_the_resume_matcher_can_keep_its_input_words() {
    let code = "\nfn resume_request() { let a = \"puoi \";\n}\nfn message() { display(\"puoi \");\n}";
    let words = literals(code);
    assert!(resume_input("host/src/chat_agent.rs", code, &words[0]));
    assert!(!resume_input("host/src/chat_agent.rs", code, &words[1]));
    assert!(!resume_input("host/src/other.rs", code, &words[0]));
}

#[test]
fn done_files_have_no_untranslated_italian() {
    let sources = sources();
    let (uses, _) = uses(&sources);
    let keys: HashSet<_> = uses.iter().map(|u| u.key.as_str()).collect();
    let mut problems = Vec::new();
    let shipped: Vec<&str> = sources.iter().map(|s| s.path.as_str()).filter(|p| !TEST_ONLY.contains(p) && !APP_TRANSLATES.contains(p)).collect();
    for &(key, english) in en::EN {
        assert_eq!(forced(false, || tr(key)), key);
        assert_eq!(forced(true, || tr(key)), english);
        let words: HashSet<_> = key.split(|c: char| !c.is_alphabetic()).map(str::to_lowercase).collect();
        let english_words = ["the", "are", "you", "your", "was", "with", "this", "that", "they"];
        let italian_words = ["dalla", "della", "nella", "delle", "degli", "questo", "questa", "puoi", "nessun", "sono", "premi", "perché", "rispondi", "nello", "viene", "errore", "richiesta"];
        if english.split(|c: char| !c.is_alphabetic()).any(|w| italian_words.contains(&w.to_lowercase().as_str())) {
            problems.push(format!("Italian prose in the English translation: {english}"));
        }
        if english_words.iter().filter(|word| words.contains(**word)).count() >= 3 {
            problems.push(format!("English prose in the Italian key: {key}"));
        }
    }
    for path in &shipped {
        let s = sources.iter().find(|s| s.path == *path).unwrap_or_else(|| panic!("missing file {path}"));
        for lit in literals(&s.code) {
            if !italian_looking(&lit.value) || keys.contains(lit.value.as_str()) || pattern(&lit.value) {
                continue;
            }
            if resume_input(path, &s.code, &lit) || project_input(path, &s.code, &lit) || KEEP.iter().any(|(f, prefix)| f == path && lit.value.starts_with(prefix)) {
                continue;
            }
            // `const NAME` with its English twin `const NAME_EN` in the same file (a model prompt
            // picked by language where it is used).
            if has_english_twin(&s.code, lit.start) {
                continue;
            }
            // `pick("italiano", "English")`: both written at the call site.
            // handle.rs's `say(italian, english)` is the same.
            // `let t = earendel_i18n::pick;` then `t("italiano", "English")`.
            // tool_text's with(Italian, English, Italian alone, English alone).
            if *path == "host/src/task_loop/handle.rs" {
                let start = s.code[..lit.start].rfind('\n').map_or(0, |i| i + 1);
                let line = s.code[start..].lines().next().unwrap();
                if let Some(call) = line.find("with(") {
                    let args = literals(&line[call + 5..]);
                    if args.len() == 4 && [0, 2].iter().any(|&i| {
                        start + call + 5 + args[i].start == lit.start
                            && !args[i + 1].value.is_empty() && !italian_looking(&args[i + 1].value)
                    }) {
                        continue;
                    }
                }
            }
            let alias = s.code.contains("let t = earendel_i18n::pick;") && s.code[..lit.start].trim_end().ends_with("t(");
            if alias || s.code[..lit.start].trim_end().ends_with("pick(") || (*path == "host/src/task_loop/handle.rs" && s.code[..lit.start].trim_end().ends_with("say(")) {
                continue;
            }
            let line = s.code[..lit.start].matches('\n').count() + 1;
            problems.push(format!("{path}:{line}: {:?}", lit.value.chars().take(90).collect::<String>()));
        }
    }
    assert!(problems.is_empty(), "Incorrect bilingual texts (tr/trf!, or KEEP with a reason):\n{}", problems.join("\n"));
}

#[test]
fn the_project_archive_has_a_name_per_language_and_both_are_read() {
    assert_eq!(in_language(true, project_archive), "project.zip");
    assert_eq!(in_language(false, project_archive), "progetto.zip");
    assert!(is_project_archive("project.zip") && is_project_archive("progetto.zip"));
    assert!(!is_project_archive("report.zip"));
}
