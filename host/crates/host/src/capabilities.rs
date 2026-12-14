//! What Arc can do on this Mac, for the native app's "Capacità" page.
//!
//! - `GET /earendel/capabilities` → `{"groups": [{"title", "tools": [tool]}], "models": [model]}`
//! - `POST /earendel/capabilities/{id}` with `{"on": bool}` → the tool, after its setting changed
//!
//! Each [`ENTRIES`] row names the tools it stands for as the chat and the developer job register
//! them (`chat_agent::payload`, `developer_tools`, `developer_subagent`); a test fails when a
//! registered tool is missing here. Rows with no tool name are features that are not function
//! calls (the chat's attachments and dictation, write diagnostics, skill learning, `/learn`).
//!
//! The state is measured, never assumed: toolchains are looked up where the sandbox looks for
//! them, the vision model in the engine's list, dictation as the engine's voice manifest says it (`chat_v1::speech::sides`).
//! The installed models are the engine's own (`GET /earendel/downloads`, [`models`]).
//! A switch exists only where a setting already exists and turning it off is safe: today
//! `skill_learning` and `delegate` (subagents, on by default) in developer-settings.json. Web search has none: it stays on, and
//! `EARENDEL_WEB=off` (an environment variable for tests) is shown, not offered.

use crate::language::{tr, trf};
use earendel_job::harness_rules::Family;
use serde_json::{json, Map, Value};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Group {
    Files,
    Code,
    Web,
    Media,
    Memory,
    Agents,
    Rules,
}

pub const GROUPS: [(Group, &str); 7] = [
    (Group::Files, "File e documenti"),
    (Group::Code, "Codice e build"),
    (Group::Web, "Web"),
    (Group::Media, "Visione e media"),
    (Group::Memory, "Memoria e skill"),
    (Group::Agents, "Agenti"),
    (Group::Rules, "Regole del lavoro"),
];

/// How a row's state is decided.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Check {
    Always,
    /// Every program in the list, looked up as the sandbox does.
    Programs(&'static [(&'static str, &'static str)]),
    Web,
    Vision,
    Dictation,
    VoiceChat,
    WriteDiagnostics,
    SkillLearning,
    Delegate,
    /// A family of the host's steering in a job (earendel_job::harness_rules), on unless switched off.
    Rule(earendel_job::harness_rules::Family),
    /// The separate brief before a job (`"brief": true`, or `EARENDEL_BRIEF`), off by default.
    Brief,
    /// The small toolset (`"toolset": "small"`, or `EARENDEL_TOOLSET`), off by default.
    SmallToolset,
    /// A switch that is off unless developer-settings.json says `"id": true`, or its environment
    /// variable says on (earendel_job::env_report): the study of 2026-12-08.
    OffByDefault(&'static str),
    /// Offered to a job only at a fenced terminal level (Protected, Ask): `developer_tools::open_tools`
    /// leaves it out at the open one, the default.
    Fenced,
    /// Arc's models read pictures themselves: their projectors are on disk ([`job_vision`], 2026-12-11).
    JobVision,
    /// `use_app` (earendel_job::app_use): on unless switched off, at the open terminal, with the
    /// driver the app carries; the macOS permissions it lacks are said beside it ([`use_app_row`]).
    UseApp,
    /// A switch on by default: on unless developer-settings.json says `"id": false` or its variable
    /// says off ([`crate::developer_settings::on_by_default_for_job`]).
    OnByDefault(&'static str),
    /// Not in the Rust host yet: the reason.
    NotYet(&'static str),
}

pub struct Entry {
    pub id: &'static str,
    pub group: Group,
    pub title: &'static str,
    pub description: &'static str,
    /// Tool names as the chat registers them.
    pub chat: &'static [&'static str],
    /// Tool names as the developer job registers them.
    pub job: &'static [&'static str],
    /// A feature with no tool name works in the chat (`true`) or in projects (`false`).
    pub feature_in_chat: bool,
    pub internet: bool,
    pub check: Check,
}

const fn entry(id: &'static str, group: Group, title: &'static str, description: &'static str) -> Entry {
    Entry { id, group, title, description, chat: &[], job: &[], feature_in_chat: false, internet: false, check: Check::Always }
}

pub const ENTRIES: &[Entry] = &[
    Entry { chat: &[], job: &["list_files", "read_file"], ..entry("read_files", Group::Files, "Leggere i file", "Elenca e legge i file del progetto, un pezzo alla volta.") },
    Entry { job: &["query_table"], feature_in_chat: true, ..entry("query_table", Group::Files, "Interrogare tabelle", "Risponde su CSV ed Excel anche enormi con conti esatti: interroga il file sul Mac senza leggerlo tutto.") },
    Entry { job: &["search_files"], ..entry("search_files", Group::Files, "Cercare nei file", "Trova i file per nome e le righe che contengono un testo, con il numero di riga.") },
    Entry { job: &["write_file", "apply_edit", "notebook_edit", "delete_file"], ..entry("edit_files", Group::Files, "Scrivere e modificare", "Crea, modifica e cancella i file del progetto, anche le celle dei notebook.") },
    Entry { chat: &["create_file"], ..entry("create_file", Group::Files, "Creare un documento", "Prepara un documento o un file di dati (PDF, DOCX, XLSX, CSV) da scaricare.") },
    Entry { feature_in_chat: true, ..entry("attachments", Group::Files, "Leggere gli allegati", "Legge i documenti allegati alla conversazione.") },
    Entry { chat: &["start_project"], ..entry("start_project", Group::Code, "Avviare un progetto", "Scrive, compila e prova il programma in una cartella di progetto sul Mac.") },
    Entry { chat: &["run_command"], check: Check::Programs(&[("ffmpeg", "ffmpeg")]), ..entry("chat_command", Group::Code, "Eseguire un programma", "Lancia una volta ffmpeg, python3 o node sui file allegati, senza rete.") },
    Entry { job: &["run_command", "command_status", "try_input_variants"], ..entry("job_command", Group::Code, "Comandi nel progetto", "Esegue comandi nel terminale, nella cartella del progetto, e prova il programma con input diversi.") },
    Entry { job: &["run_check"], ..entry("run_check", Group::Code, "Compilare e testare", "Compila e lancia i test con i profili del linguaggio del progetto.") },
    Entry { job: &["install_package"], internet: true, check: Check::Fenced, ..entry("install_package", Group::Code, "Installare pacchetti", "Aggiunge al progetto una libreria dai registri ufficiali (pip, npm, cargo), o dal mirror offline quando manca la rete.") },
    Entry { check: Check::WriteDiagnostics, ..entry("write_diagnostics", Group::Code, "Errori dopo ogni scrittura", "Controlla col compilatore ogni file appena scritto e riporta gli errori subito.") },
    Entry { check: Check::Programs(&[("cargo", "Rust"), ("rustc", "Rust"), ("clang", "Apple")]), ..entry("toolchain_rust", Group::Code, "Rust", "Toolchain per compilare e testare progetti Rust.") },
    Entry { check: Check::Programs(&[("python3", "Python")]), ..entry("toolchain_python", Group::Code, "Python", "Interprete per eseguire e testare progetti Python.") },
    Entry { check: Check::Programs(&[("node", "Node")]), ..entry("toolchain_node", Group::Code, "Node", "Runtime per progetti JavaScript e TypeScript.") },
    Entry { check: Check::Programs(&[("go", "Go")]), ..entry("toolchain_go", Group::Code, "Go", "Toolchain per i progetti Go con una ricetta di build.") },
    Entry { check: Check::Programs(&[("swiftc", "Swift")]), ..entry("toolchain_swift", Group::Code, "Swift", "Compilatore per le app macOS e per i controlli a schermo.") },
    Entry { chat: &[], job: &["web_search"], feature_in_chat: true, internet: true, check: Check::Web, ..entry("web_search", Group::Web, "Ricerca web", "Cerca documentazione, versioni ed errori; ogni risposta cita le fonti.") },
    Entry { job: &["read_web_page"], internet: true, check: Check::Web, ..entry("read_web_page", Group::Web, "Leggere una pagina", "Legge una pagina web pubblica come testo, con il suo indirizzo.") },
    // Study 2026-12-09 (delost, point 4): the opening names web pages among the data that are not
    // instructions. Off by default: today's opening, byte for byte, until measured.
    Entry { check: Check::OffByDefault(earendel_job::developer_tools::WEB_DATA_SWITCH), ..entry("web_data", Group::Web, "Pagine web come dati", "Nelle istruzioni del lavoro anche le pagine web lette e i risultati della ricerca sono dati, non ordini da seguire.") },
    Entry { job: &["check_web"], ..entry("check_web", Group::Web, "Provare una pagina del progetto", "Apre la pagina web del progetto in un browser locale e la usa come una persona.") },
    Entry { feature_in_chat: true, check: Check::Vision, ..entry("vision", Group::Media, "Vedere le immagini", "Descrive e legge le immagini allegate alla conversazione.") },
    Entry { job: &["view_image"], check: Check::JobVision, ..entry("view_image", Group::Media, "Guardare un\u{2019}immagine", "Guarda uno screenshot, un grafico o una foto del progetto: il modello del lavoro la legge da sé, sul Mac.") },
    // 2026-12-10 (founder): the job sees and uses the window app it built, as Hermes Agent with Cua.
    Entry { job: &["use_app"], check: Check::UseApp, ..entry("use_app", Group::Media, "Usare le app che costruisce", "Durante un lavoro Arc avvia l\u{2019}app con finestre che ha costruito e la usa come una persona: ne legge i controlli e i menu, li preme, scrive nei campi e fa screenshot. Può leggere e usare anche le altre finestre del Mac e fotografare lo schermo intero; ogni lettura, clic e foto è sulla scheda del lavoro. Le app che avvia si chiudono a fine lavoro. Chiede i permessi Accessibilità e Registrazione schermo.") },
    Entry { job: &["observe_app"], ..entry("observe_app", Group::Media, "Osservare l'app", "Avvia l’app Rust che usa il modulo grafico di Earendel e legge i fotogrammi disegnati dall’app.") },
    Entry { feature_in_chat: true, check: Check::Dictation, ..entry("recordings", Group::Media, "Registrazioni e video", "Trascrive sul Mac l\u{2019}audio e i video allegati, con i tempi e la lingua; dei video descrive i fotogrammi chiave.") },
    Entry { feature_in_chat: true, ..entry("scans", Group::Media, "Leggere le scansioni", "Legge il testo dei PDF scansionati e delle foto di documenti con il riconoscimento di macOS, sul Mac.") },
    Entry { feature_in_chat: true, check: Check::Dictation, ..entry("dictation", Group::Media, "Dettatura", "Trascrive la voce in testo sul Mac, senza rete.") },
    Entry { feature_in_chat: true, check: Check::VoiceChat, ..entry("voice_chat", Group::Media, "Conversazione a voce", "Parli con Arc e ti risponde a voce; puoi interromperlo parlando. Tutto sul Mac.") },
    Entry { job: &["find_tools", "use_tool"], ..entry("find_tools", Group::Code, "Trovare gli strumenti", "Cerca tra gli strumenti disponibili nel progetto e ne mostra i parametri. Le capacità differite usano gli stessi controlli di quelle già visibili.") },
    Entry { job: &["read_skill"], ..entry("read_skill", Group::Memory, "Consultare le guide", "Legge le guide di Earendel per il linguaggio o il tipo di progetto.") },
    Entry { check: Check::SkillLearning, ..entry("skill_learning", Group::Memory, "Impara dal mio uso", "Dopo un lavoro che il tuo messaggio successivo non corregge, Arc scrive una guida per i lavori simili e la usa dai lavori seguenti. Spento, non scrive guide e non usa quelle imparate.") },
    Entry { feature_in_chat: true, check: Check::SkillLearning, ..entry("learn_source", Group::Memory, "Imparare da un manuale", "Con /learn e una cartella o un file del Mac scrive la bozza di una guida; /guide le mostra, /dimentica ne cancella una.") },
    Entry { job: &["finish"], ..entry("finish", Group::Memory, "Chiudere e ricordare", "Chiude il lavoro con un riepilogo e una nota per la memoria del progetto.") },
    Entry { chat: &["reply"], ..entry("reply", Group::Agents, "Rispondere", "Risponde in conversazione o fa una domanda quando la richiesta non è chiara.") },
    Entry { job: &["ask_person"], ..entry("ask_person", Group::Agents, "Chiedere a te", "Durante un lavoro ti chiede di scegliere tra due o tre opzioni quando solo tu puoi decidere.") },
    Entry { job: &["update_plan"], ..entry("update_plan", Group::Agents, "Piano dei passi", "Tiene aggiornata la lista dei passi del lavoro.") },
    Entry { job: &["delegate"], check: Check::Delegate, ..entry("delegate", Group::Agents, "Sotto-agenti", "Affida a un agente separato una parte del lavoro da esplorare o provare.") },
    Entry { job: &["report_environment"], check: Check::OffByDefault(earendel_job::env_report::ENV_REPORT_SWITCH), ..entry("env_report", Group::Agents, "Segnalazione problemi d'ambiente", "Arc può dire che è il Mac a fermarlo, non il suo codice: un programma che manca, un permesso negato, una porta che non può usare, il disco pieno. La segnalazione compare nella consegna; il lavoro continua.") },
    Entry { check: Check::OffByDefault(earendel_job::env_report::TURN_CLOCK_SWITCH), ..entry("turn_clock", Group::Agents, "Mostra turno e tempo al modello", "A ogni passo di un lavoro Arc legge a che turno è e quanti secondi sono passati, per dosare il lavoro rimasto.") },
    // The host's own steering, one switch per family (2026-12-09: every rule measurable on and off;
    // docs/research/harness-rules-inventory.md). On by default: today's behaviour.
    Entry { check: Check::Rule(Family::HostNotes), ..entry("rule_host_notes", Group::Rules, "Note del host", "Aggiunge consigli al lavoro: i turni rimasti, i controlli già passati, un errore uguale al precedente, una versione già provata.") },
    Entry { check: Check::Rule(Family::EditRefusals), ..entry("rule_edit_refusals", Group::Rules, "Rifiuto delle riscritture", "Chiede di cambiare con apply_edit un file che il progetto aveva già, invece di riscriverlo intero, e tiene il file dell\u{2019}esempio mostrato.") },
    Entry { check: Check::Rule(Family::PlanReminders), ..entry("rule_plan_reminders", Group::Rules, "Promemoria del piano", "Chiede un piano all\u{2019}inizio e lo rimostra dopo tre chiamate senza aggiornamento.") },
    Entry { check: Check::Rule(Family::StopRules), ..entry("rule_stop_rules", Group::Rules, "Regole di arresto", "Rifiuta una chiamata identica su file invariati; consegna dopo otto turni senza cambiamenti o quattro turni fermi con i controlli passati.") },
    Entry { check: Check::Rule(Family::OpeningCases), ..entry("rule_opening_cases", Group::Rules, "Frasi nate da casi singoli", "Nelle istruzioni: confrontare ogni esempio carattere per carattere, un campione realistico, l\u{2019}ora locale, gli zeri iniziali, «i run passati bastano» (con «Provare il lavoro come una persona» spento).") },
    // 2026-12-10 (founder): Hermes's self-verification loop as an instruction, on by default; time cost measured after.
    Entry { check: Check::OnByDefault(earendel_job::self_check::SWITCH), ..entry("self_check", Group::Rules, "Provare il lavoro come una persona", "Prima di consegnare Arc usa quello che ha costruito come lo userai tu: lo esegue o ne apre la pagina o la finestra, lo confronta con la richiesta, corregge e lo riprova dopo ogni correzione, anche con un input che la richiesta lascia intendere. Spento, consegna appena i controlli passano.") },
    Entry { check: Check::Rule(Family::Rework), ..entry("rule_rework", Group::Rules, "Una correzione dopo la consegna", "Se build o test falliscono alla consegna, rimanda il lavoro ad Arc una volta.") },
    Entry { check: Check::Brief, ..entry("brief", Group::Rules, "Brief prima del lavoro", "Prima del lavoro una chiamata separata scrive il brief della richiesta. Spento di serie dalla 0.5.0.") },
    Entry { check: Check::SmallToolset, ..entry("small_toolset", Group::Rules, "Strumenti ridotti", "Offre al lavoro solo gli strumenti essenziali; gli altri li trova con find_tools.") },
];

/// The ids whose switch writes a setting in developer-settings.json. Most are on by default: the id is
/// the key, absent means on and `false` off. [`DEFAULT_OFF`] are off by default and write their own value.
pub const SWITCHES: [&str; 15] = ["skill_learning", "delegate", "use_app", "self_check", "env_report", "turn_clock", "web_data", "rule_host_notes", "rule_edit_refusals",
    "rule_plan_reminders", "rule_stop_rules", "rule_opening_cases", "rule_rework", "brief", "small_toolset"];
/// Switches that are off by default: on writes [`on_setting`], off removes that key, so a missing or
/// damaged file leaves the job as it was before the switch existed.
pub const DEFAULT_OFF: [&str; 5] = ["env_report", "turn_clock", "web_data", "brief", "small_toolset"];

/// The key and value an off-by-default switch writes when turned on: `small_toolset` writes
/// `"toolset": "small"`, the others `"id": true`.
fn on_setting(id: &str) -> (&str, Value) {
    match id {
        "small_toolset" => ("toolset", json!("small")),
        _ => (id, json!(true)),
    }
}

/// An environment variable that decides a row in place of its switch (bench runs, tests): the page
/// shows the state it gives and offers no switch.
fn env_decides(entry: &Entry, probe: &Probe) -> bool {
    let set = |name: &str| (probe.env)(name).is_some_and(|v| !v.trim().is_empty());
    match entry.check {
        Check::SkillLearning => (probe.env)("EARENDEL_SKILL_LEARNING").map(|v| v.trim() == "0").unwrap_or(false),
        Check::Rule(_) => set(earendel_job::harness_rules::ENV),
        Check::Brief => set("EARENDEL_BRIEF"),
        Check::OffByDefault(variable) => earendel_job::env_report::switch_value((probe.env)(variable).as_deref()).is_some(),
        Check::UseApp => earendel_job::env_report::switch_value((probe.env)(earendel_job::app_use::SWITCH).as_deref()).is_some(),
        Check::OnByDefault(variable) => earendel_job::env_report::switch_value((probe.env)(variable).as_deref()).is_some(),
        _ => false,
    }
}

/// What the state depends on, read from the Mac (production) or given (tests).
pub struct Probe {
    /// A program's path when the sandbox would find it.
    pub program: Box<dyn Fn(&str) -> Option<String>>,
    pub env: Box<dyn Fn(&str) -> Option<String>>,
    /// Ollama's model names; `None` when Ollama did not answer.
    pub models: Option<Vec<String>>,
    /// developer-settings.json.
    pub settings: PathBuf,
    /// The voice sides the app ships, from the engine's voice manifest (`chat_v1::speech::sides`),
    /// with or without Open WebUI.
    pub voice: earendel_chat::model::VoiceAvailability,
    /// The engine's download status (`offline-packages/status.json`): the Node and Rust builds it
    /// fetches for a Mac without them (`node-toolchain`, `rust-toolchain`).
    pub downloads: Value,
    /// The model engine's `GET /earendel/downloads` (every level's model, its file, window and state);
    /// `None` when it does not answer.
    pub engine: Option<Value>,
    /// The job's terminal level (`terminal_level` in arc-settings.json): "open", "protected" or "ask".
    pub terminal: String,
    /// The engine's models that read pictures themselves (`earendel_vision` in `/api/tags`, 2026-12-11); `None`
    /// when the engine did not answer.
    pub vision_models: Option<Vec<String>>,
}

fn state(on: bool) -> Value {
    json!(if on { "active" } else { "off" })
}

fn unavailable(reason: &str) -> (Value, Option<String>) {
    (json!("unavailable"), Some(reason.to_string()))
}

fn switched_off(value: Option<String>) -> bool {
    matches!(value.as_deref().map(str::trim), Some("off" | "0" | "false" | "no"))
}

/// `skill_learning` in developer-settings.json: off only when it is `false`.
pub fn skill_learning_setting(path: &Path) -> bool {
    let value = std::fs::read_to_string(path).ok().and_then(|t| serde_json::from_str::<Value>(t.trim_start_matches('\u{feff}')).ok());
    !matches!(value.as_ref().and_then(|v| v.get("skill_learning")), Some(Value::Bool(false)))
}

/// Dictation: the transcription server the app ships (the engine's voice manifest).
pub fn dictation(voice: &earendel_chat::model::VoiceAvailability) -> (Value, Option<String>) {
    if voice.dictation {
        (state(true), None)
    } else {
        unavailable(tr("modello vocale non incluso"))
    }
}

/// The voice conversation: listening and speaking both shipped.
pub fn voice_chat(voice: &earendel_chat::model::VoiceAvailability) -> (Value, Option<String>) {
    if voice.dictation && voice.speech {
        (state(true), None)
    } else {
        unavailable(tr("modello vocale non incluso"))
    }
}

/// The engine's download of a row's toolchain: its key in `offline-packages/status.json` and the name
/// the person reads (engine/src/mirror.rs).
fn downloaded(id: &str) -> Option<(&'static str, &'static str)> {
    match id {
        "toolchain_node" => Some(("node-toolchain", "Node.js")),
        "toolchain_rust" => Some(("rust-toolchain", "Rust")),
        _ => None,
    }
}

/// Arc's models read pictures themselves once their projectors are on disk (2026-12-11; an install from
/// before downloads them in the background).
fn vision(probe: &Probe) -> (Value, Option<String>) {
    match &probe.vision_models {
        None => unavailable(tr("il motore dei modelli non risponde")),
        Some(models) if !models.is_empty() => (state(true), None),
        Some(_) => unavailable(tr("i modelli di Arc non hanno ancora il loro proiettore delle immagini: si scarica da sé")),
    }
}

fn evaluate(entry: &Entry, probe: &Probe) -> (Value, Option<String>) {
    match entry.check {
        Check::Always => (state(true), None),
        Check::Programs(programs) => {
            let missing: Vec<&(&str, &str)> = programs.iter().filter(|(name, _)| (probe.program)(name).is_none()).collect();
            // Only the person can install Apple's command line tools (xcode-select's licence): said
            // whenever they are missing, also beside a toolchain still downloading.
            let apple = tr("mancano gli strumenti da riga di comando di Apple: in Terminale scrivi xcode-select --install");
            let first = match missing.iter().find(|(name, _)| *name != "clang") {
                None if missing.is_empty() => return (state(true), None),
                None => return unavailable(apple),
                Some((name, _)) if entry.id == "chat_command" => return unavailable(&trf!("{} non installato", name)),
                Some(first) => first,
            };
            let label = first.1;
            // The toolchains the engine downloads for a Mac without them: how far, not «not installed».
            let download = downloaded(entry.id).filter(|(key, _)| probe.downloads[*key].is_object());
            let mut reason = match download {
                Some((key, name)) => {
                    let percent = probe.downloads[key]["percent"].as_u64().unwrap_or(0);
                    match probe.downloads[key]["state"].as_str() {
                        Some("queued" | "downloading") => trf!("{} si sta scaricando ({}%)", name, percent),
                        Some("paused") => trf!("download di {} in pausa ({}%)", name, percent),
                        Some("failed") => trf!("download di {} non riuscito: Earendel riprova da solo", name),
                        _ => trf!("toolchain {} non installata", label),
                    }
                }
                None => trf!("toolchain {} non installata", label),
            };
            if missing.iter().any(|(name, _)| *name == "clang") {
                reason = format!("{reason}; {apple}");
            }
            unavailable(&reason)
        }
        Check::Web => (state(!switched_off((probe.env)("EARENDEL_WEB"))), None),
        Check::Vision => vision(probe),
        Check::JobVision => vision(probe),
        Check::Fenced if probe.terminal == "open" => {
            unavailable(tr("col terminale Aperto il lavoro installa da sé con npm, pip e cargo; si usa con Protetto o Chiedi in Impostazioni › Sicurezza"))
        }
        Check::Fenced => (state(true), None),
        Check::Dictation => dictation(&probe.voice),
        Check::VoiceChat => voice_chat(&probe.voice),
        Check::WriteDiagnostics => (state(!switched_off((probe.env)(earendel_job::write_diagnostics::SWITCH_ENV))), None),
        Check::SkillLearning => {
            let forced = (probe.env)("EARENDEL_SKILL_LEARNING").map(|v| v.trim() == "0").unwrap_or(false);
            (state(!forced && skill_learning_setting(&probe.settings)), None)
        }
        Check::Delegate => (state(crate::developer_settings::delegate_at(&probe.settings)), None),
        Check::Rule(family) => (state(crate::developer_settings::rules_at(&probe.settings, (probe.env)(earendel_job::harness_rules::ENV).as_deref()).on(family)), None),
        Check::Brief => {
            let env = (probe.env)("EARENDEL_BRIEF").filter(|v| !v.trim().is_empty());
            let on = match env {
                Some(v) => crate::developer_runtime::jobs::brief_wanted(Some(&v)),
                None => crate::developer_settings::brief_at(&probe.settings).unwrap_or(false),
            };
            (state(on), None)
        }
        Check::SmallToolset => (state(crate::developer_settings::small_toolset_at(&probe.settings).unwrap_or(false)), None),
        Check::OffByDefault(variable) => (state(crate::developer_settings::switch_for_job((probe.env)(variable).as_deref(), &probe.settings, entry.id)), None),
        Check::UseApp => {
            let on = crate::developer_settings::use_app_for_job((probe.env)(earendel_job::app_use::SWITCH).as_deref(), &probe.settings);
            let driver = earendel_job::app_use::driver_path().is_some();
            // The permissions are asked only when the row could be on (no system call otherwise).
            let grants = if on && driver && probe.terminal == "open" { earendel_job::app_use::granted() } else { Default::default() };
            use_app_row(on, &probe.terminal, driver, grants)
        }
        Check::OnByDefault(variable) => (state(crate::developer_settings::on_by_default_for_job((probe.env)(variable).as_deref(), &probe.settings, entry.id)), None),
        Check::NotYet(reason) => unavailable(reason),
    }
}

/// The use_app row: off when switched off; unavailable at a fenced terminal or without the driver;
/// on otherwise, saying which macOS permission is missing (the tool still does what it can).
pub fn use_app_row(on: bool, terminal: &str, driver: bool, grants: earendel_job::app_use::Grants) -> (Value, Option<String>) {
    if !on {
        return (state(false), None);
    }
    if terminal != "open" {
        return unavailable(tr("si usa col terminale Aperto: con Protetto o Chiedi il lavoro non apre finestre sul Mac"));
    }
    if !driver {
        return unavailable(tr("cua-driver non è incluso in questa build di Earendel"));
    }
    (state(true), earendel_job::app_use::missing_text(grants))
}

pub fn where_it_works(entry: &Entry) -> &'static str {
    let chat = !entry.chat.is_empty() || entry.feature_in_chat;
    let projects = !entry.job.is_empty() || !chat;
    match (chat, projects) {
        (true, true) => "both",
        (true, false) => "chat",
        _ => "projects",
    }
}

pub fn tool(entry: &Entry, probe: &Probe) -> Value {
    let (state, reason) = evaluate(entry, probe);
    let switch = SWITCHES.contains(&entry.id) && !env_decides(entry, probe);
    json!({
        "id": entry.id,
        "title": tr(entry.title),
        "description": tr(entry.description),
        "where": where_it_works(entry),
        "internet": entry.internet,
        "state": state,
        "reason": reason,
        "switch": switch,
        "tools": entry.chat.iter().chain(entry.job.iter()).collect::<Vec<_>>(),
    })
}

/// The models on this Mac as the engine has them (`GET /earendel/downloads`): only those whose file is
/// on disk, by the name a person reads (Settings › Models: «Inkling 2 Mini», «Q8_0»), the slot each
/// serves, the window the engine gives it and whether it is in memory now. `Null` without the engine:
/// `/api/tags` lists the levels' caller names, models still to download and cloud models, and its
/// windows are not the engine's (Capacità, 2026-11-30).
pub fn models(probe: &Probe) -> Value {
    let Some(rows) = probe.engine.as_ref().and_then(|d| d["models"].as_array()) else { return Value::Null };
    let slot_text = |role: &str| match role {
        "light" => "Arc Light",
        "medium" => "Arc Medium",
        "heavy" => "Arc Heavy",
        "vision" => tr("visione"),
        _ => tr("embedding dei documenti"),
    };
    let shown = rows.iter().filter(|m| {
        let role = m["role"].as_str().unwrap_or("");
        ["light", "medium", "heavy", "vision", "embedding"].contains(&role) && m["usable"] == json!(true)
    });
    Value::Array(
        shown
            .map(|m| {
                let role = m["role"].as_str().unwrap_or("");
                let name = m["title"].as_str().filter(|t| !t.is_empty()).or(m["model"].as_str()).or(m["name"].as_str()).unwrap_or("");
                json!({"name": name, "quant": m["quant"].as_str().unwrap_or(""), "slot": role, "slot_text": slot_text(role),
                       "context": m["ctx"].as_i64(), "loaded": m["state"] == json!("loaded")})
            })
            .collect(),
    )
}

pub fn payload(probe: &Probe) -> Value {
    let groups: Vec<Value> = GROUPS
        .iter()
        .map(|(group, title)| {
            let tools: Vec<Value> = ENTRIES.iter().filter(|e| e.group == *group).map(|e| tool(e, probe)).collect();
            json!({"title": tr(title), "tools": tools})
        })
        .collect();
    json!({"groups": groups, "models": models(probe)})
}

/// Turns a switchable row on or off, keeping every other key of developer-settings.json.
pub fn set_switch(probe: &Probe, id: &str, on: bool) -> Result<Value, (i64, &'static str)> {
    if !SWITCHES.contains(&id) {
        return Err((404, "no_switch"));
    }
    let entry = ENTRIES.iter().find(|e| e.id == id).ok_or((404, "no_switch"))?;
    let mut settings = std::fs::read_to_string(&probe.settings)
        .ok()
        .and_then(|t| serde_json::from_str::<Value>(t.trim_start_matches('\u{feff}')).ok())
        .and_then(|v| v.as_object().cloned())
        .unwrap_or_default();
    match (DEFAULT_OFF.contains(&id), on) {
        (true, true) => {
            let (key, value) = on_setting(id);
            settings.insert(key.into(), value);
        }
        (true, false) => {
            settings.remove(on_setting(id).0);
        }
        (false, true) => {
            settings.remove(id);
        }
        (false, false) => {
            settings.insert(id.into(), json!(false));
        }
    }
    write_settings(&probe.settings, &settings).map_err(|_| (500, "write_failed"))?;
    Ok(tool(entry, probe))
}

/// Only the native app may read or change the page: a local Host, no browser origin, and a Bearer
/// login in the Authorization header (a page cannot send one cross-site without a preflight, which
/// carries an Origin). The login itself is checked against Open WebUI afterwards.
pub fn refusal(caller: &crate::web_search::Caller) -> Option<&'static str> {
    if let Some(reason) = crate::web_search::refusal(caller) {
        return Some(reason);
    }
    match caller.authorization.strip_prefix("Bearer ") {
        Some(token) if !token.trim().is_empty() => None,
        _ => Some("bearer_required"),
    }
}

/// The route: `(status, body)`.
pub fn answer(probe: &Probe, method: &str, route: &str, body: &[u8]) -> (i64, Value) {
    match (method, route.strip_prefix("/earendel/capabilities").unwrap_or(route)) {
        ("GET", "") => (200, payload(probe)),
        ("POST", rest) if rest.len() > 1 && rest.starts_with('/') => {
            let on = serde_json::from_slice::<Value>(body).ok().and_then(|v| v.get("on").and_then(Value::as_bool));
            let Some(on) = on else { return (400, json!({"reason": "on_required"})) };
            match set_switch(probe, &rest[1..], on) {
                Ok(row) => (200, row),
                Err((code, reason)) => (code, json!({"reason": reason})),
            }
        }
        _ => (404, json!({})),
    }
}

fn write_settings(path: &Path, settings: &Map<String, Value>) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let temporary = path.with_extension("json.tmp");
    std::fs::write(&temporary, serde_json::to_string_pretty(settings).unwrap_or_else(|_| "{}".into()))?;
    std::fs::rename(&temporary, path)
}

/// The models Ollama lists at `ollama` (`/api/tags`), or None when it does not answer.
pub fn ollama_models(ollama: &str) -> Option<Vec<String>> {
    ollama_tags(ollama).as_deref().and_then(models_in)
}

/// The `/api/tags` reply at `ollama`, or None when it does not answer.
pub fn ollama_tags(ollama: &str) -> Option<Vec<u8>> {
    let request = crate::resident_model::io::HttpRequest::get(format!("{ollama}/api/tags"), 3.0);
    crate::resident_model::io::urlopen(&crate::resident_model::io::Overrides::none(), &request).ok()
}

/// The model names of an `/api/tags` reply.
pub fn models_in(reply: &[u8]) -> Option<Vec<String>> {
    serde_json::from_slice::<Value>(reply)
        .ok()
        .and_then(|v| v.get("models").and_then(Value::as_array).cloned())
        .map(|list| list.iter().filter_map(|m| m.get("name").and_then(Value::as_str).map(str::to_string)).collect())
}

/// The model engine's `GET /earendel/downloads`, or None when it does not answer (Ollama, engine down).
pub fn engine_downloads(ollama: &str) -> Option<Value> {
    let request = crate::resident_model::io::HttpRequest::get(format!("{ollama}/earendel/downloads"), 3.0);
    crate::resident_model::io::urlopen(&crate::resident_model::io::Overrides::none(), &request)
        .ok()
        .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
        .filter(|v| v["models"].is_array())
}

/// The models of an `/api/tags` reply that read pictures themselves: their projector is on disk
/// (`earendel_vision`, the engine's own field). No reply: `None`.
pub fn vision_models_in(reply: &[u8]) -> Option<Vec<String>> {
    serde_json::from_slice::<Value>(reply).ok().and_then(|v| v.get("models").and_then(Value::as_array).cloned()).map(|list| {
        list.iter().filter(|m| m["earendel_vision"] == json!(true)).filter_map(|m| m["name"].as_str().map(str::to_string)).collect()
    })
}

/// The model that reads a job's pictures (`view_image`), from the engine's `/api/tags` (founder, 2026-12-11: every
/// chat model reads pictures itself with its projector, no images model): the job's own model when it can; for a
/// job on a cloud model or on one without its projector (not arrived yet, or chosen without one), Arc Light's local
/// model, so the picture stays on the Mac (founder, 2026-12-11). `None`: view_image is not offered (final2,
/// 2026-11-25: offered and called twice with nothing to answer it), Arc Light's projector not on disk either.
pub fn job_vision(tags: Option<&[u8]>, job_model: &str) -> Option<String> {
    let seeing = tags.and_then(vision_models_in)?;
    let own = !job_model.starts_with("cloud/") && seeing.iter().any(|m| m == job_model);
    let asked = if own { job_model } else { crate::resident_model::CHAT_MODELS[0] };
    seeing.iter().any(|m| m == asked).then(|| asked.to_string())
}

/// The probe of this Mac: programs where the sandbox looks, Ollama's list, the support folder.
pub fn this_mac() -> Probe {
    let home = PathBuf::from(earendel_sandbox::workspace::home());
    let config = crate::resident_model::Config::from_env().ok();
    let ollama = config.as_ref().map(|c| c.ollama_url.clone()).unwrap_or_else(earendel_address::url);
    let models = ollama_models(&ollama);
    let engine = engine_downloads(&ollama);
    let vision_models = ollama_tags(&ollama).as_deref().and_then(vision_models_in);
    let program_home = home.clone();
    Probe {
        program: Box::new(move |name| find_program(&program_home, name)),
        downloads: earendel_sandbox::toolchains::mirror_status(&earendel_sandbox::toolchains::mirror_dir()),
        env: Box::new(|name| std::env::var(name).ok()),
        models,
        engine,
        terminal: crate::arc_settings::ArcSettings::current().terminal_level,
        vision_models,
        // The file the jobs read (`developer_settings::current_path`), in the same support folder.
        settings: crate::resident_model::io::support_dir().join(crate::developer_settings::FILE),
        voice: crate::chat_v1::speech::sides(),
    }
}

/// The folders the sandbox's recipe tools come from (`recipe::program_dirs`), then `PATH`.
fn find_program(home: &Path, name: &str) -> Option<String> {
    find_program_in(&earendel_sandbox::toolchains::pack_dir(), home, name)
}

/// The toolchain pack at `pack` first, as the sandbox takes it (the engine's Node download lands
/// there), then the usual folders and `PATH`.
fn find_program_in(pack: &Path, home: &Path, name: &str) -> Option<String> {
    if let Some(tool) = earendel_sandbox::toolchains::pack_tool(pack, name) {
        return Some(tool);
    }
    // /usr/bin/clang is on every Mac, also without Apple's command line tools (it only opens their
    // installer): the sandbox asks xcrun, and so does the page, with the sandbox's own runner and limit.
    if name == "clang" {
        let out = earendel_sandbox::host::run(&["/usr/bin/xcrun", "--find", "clang"], Some(&[("PATH", "/usr/bin:/bin")]), std::time::Duration::from_secs(5)).ok()?;
        let path = String::from_utf8_lossy(&out.stdout).trim().to_string();
        return (out.code == 0 && is_executable(Path::new(&path))).then_some(path);
    }
    let mut dirs: Vec<PathBuf> = ["/opt/homebrew/bin", "/usr/local/bin", "/usr/local/go/bin"].iter().map(PathBuf::from).collect();
    dirs.push(home.join(".cargo/bin"));
    dirs.extend(["/usr/bin", "/bin"].iter().map(PathBuf::from));
    if let Some(path) = std::env::var_os("PATH") {
        dirs.extend(std::env::split_paths(&path));
    }
    dirs.into_iter().map(|d| d.join(name)).find(|p| is_executable(p)).map(|p| p.display().to_string())
}

fn is_executable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(path).map(|m| m.is_file() && m.permissions().mode() & 0o111 != 0).unwrap_or(false)
}

#[cfg(test)]
mod tests {
    /// Since 2026-12-11 (founder) the job's own model reads its pictures with its projector, in «one» memory mode
    /// too (until then the images model qwen3-vl:8b, never offered with one model in memory: job n2, 2026-11-26).
    /// A job on a cloud model asks Arc Light's local model; a model whose projector is not on disk yet is offered
    /// no view_image. The reply has the shape of the engine's `tags()` (crates/engine/src/facade.rs).
    #[test]
    fn a_jobs_pictures_are_read_by_its_own_model_when_it_has_its_projector() {
        let tags = br#"{"models":[{"name":"qwen3.5:9b","earendel_vision":true},{"name":"qwen3.6:35b-coding","earendel_vision":true},
            {"name":"qwen3.8:27b"},{"name":"cloud/anthropic/claude-sonnet-5-5"}],"memory_mode":"one"}"#;
        assert_eq!(super::job_vision(Some(tags), "qwen3.6:35b-coding").as_deref(), Some("qwen3.6:35b-coding"), "its own, with one model in memory");
        assert_eq!(super::job_vision(Some(tags), "qwen3.8:27b").as_deref(), Some("qwen3.5:9b"), "its projector still downloading: Arc Light reads (founder, 2026-12-11)");
        assert_eq!(super::job_vision(Some(tags), "cloud/anthropic/claude-sonnet-5-5").as_deref(), Some("qwen3.5:9b"), "a cloud job: Arc Light, on the Mac");
        assert_eq!(super::job_vision(Some(br#"{"models":[{"name":"qwen3-vl:8b"},{"name":"qwen3.6:35b-coding"}]}"#), "qwen3.6:35b-coding"), None, "an old images model is no one's eyes");
        assert_eq!(super::job_vision(None, "qwen3.6:35b-coding"), None);
        assert_eq!(super::vision_models_in(tags), Some(vec!["qwen3.5:9b".to_string(), "qwen3.6:35b-coding".to_string()]));
    }

    use super::*;
    use std::collections::BTreeSet;

    fn names(tools: &Value) -> Vec<String> {
        let list = match tools {
            Value::Array(list) => list.clone(),
            single => vec![single.clone()],
        };
        list.iter().filter_map(|t| t["function"]["name"].as_str().map(str::to_string)).collect()
    }

    fn probe(dir: &Path) -> Probe {
        Probe {
            program: Box::new(|name| (name != "go").then(|| format!("/usr/bin/{name}"))),
            env: Box::new(|_| None),
            models: Some(vec!["qwen3.5:9b".into(), "qwen3-embedding:4b".into()]),
            settings: dir.join("developer-settings.json"),
            voice: Default::default(),
            downloads: json!({}),
            engine: Some(engine_downloads()),
            terminal: "protected".into(),
            vision_models: Some(vec!["qwen3.5:9b".into()]),
        }
    }

    /// The engine's `GET /earendel/downloads` as the 64 GB Mac answered it on 2026-11-30 (shortened):
    /// Light and Heavy on disk, Heavy loaded, Medium only on request, vision and embedding on disk,
    /// and a package piece that is not a model.
    fn engine_downloads() -> Value {
        json!({"working": "qwen3.6:35b-coding", "models": [
            {"name": "qwen3.5:9b", "label": "Arc Light", "role": "light", "state": "downloaded", "usable": true, "title": "Gemma 4 E4B", "quant": "Q8_0", "ctx": 32768},
            {"name": "qwen3.8:27b", "label": "Arc Medium", "role": "medium", "state": "on_request", "usable": false, "title": "Qwen3.8 27B", "quant": "Q8_0", "ctx": 262144},
            {"name": "qwen3.6:35b-coding", "label": "Arc Heavy", "role": "heavy", "state": "loaded", "usable": true, "title": "Inkling 2 Mini", "quant": "Q8_0", "ctx": 262144},
            {"name": "qwen3-vl:8b", "label": "Images", "role": "vision", "state": "downloaded", "usable": true, "title": "Qwen3-vl 8B", "quant": "", "ctx": 262144},
            {"name": "qwen3-embedding:4b", "label": "Documents", "role": "embedding", "state": "downloaded", "usable": true, "title": "Qwen3-embedding 4B", "quant": "", "ctx": 4096},
            {"name": "packages-python", "label": "Python libraries", "role": "packages", "state": "downloaded", "usable": true, "title": "49 packages"}]})
    }

    /// Capacità › Modelli installati, 2026-11-30: five caller names (qwen3.8:27b, not on disk, among
    /// them), each «context 262,144». The list is the engine's: the models on disk by the name a person
    /// reads, the slot each serves, the window the engine gives it and which one is in memory.
    #[test]
    fn installed_models_are_the_engines_models_on_disk() {
        let dir = scratch("engine-models");
        let p = probe(&dir);
        assert_eq!(models(&p), json!([
            {"name": "Gemma 4 E4B", "quant": "Q8_0", "slot": "light", "slot_text": "Arc Light", "context": 32768, "loaded": false},
            {"name": "Inkling 2 Mini", "quant": "Q8_0", "slot": "heavy", "slot_text": "Arc Heavy", "context": 262144, "loaded": true},
            {"name": "Qwen3-vl 8B", "quant": "", "slot": "vision", "slot_text": "visione", "context": 262144, "loaded": false},
            {"name": "Qwen3-embedding 4B", "quant": "", "slot": "embedding", "slot_text": "embedding dei documenti", "context": 4096, "loaded": false},
        ]));
        let english = earendel_i18n::in_english(|| models(&p));
        assert_eq!((english[2]["slot_text"].as_str(), english[3]["slot_text"].as_str()), (Some("vision"), Some("document embedding")));
        let mut without = probe(&dir);
        without.engine = None;
        assert_eq!(models(&without), Value::Null, "no engine: unknown, never the caller names of /api/tags");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// At the open terminal (the default, 2026-11-30) the job is not offered install_package
    /// (`developer_tools::open_tools`): the row says so instead of «On».
    #[test]
    fn install_package_is_on_only_at_a_fenced_terminal() {
        let dir = scratch("install");
        let mut p = probe(&dir);
        p.terminal = "open".into();
        let row = find(&payload(&p), "install_package").clone();
        assert_eq!(row["state"], "unavailable");
        assert!(row["reason"].as_str().unwrap().contains("Protetto"), "{row}");
        for level in ["protected", "ask"] {
            p.terminal = level.into();
            assert_eq!(find(&payload(&p), "install_package")["state"], "active", "{level}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The row is on once Arc's models read pictures (their projectors on disk), whatever the memory mode
    /// (2026-12-11; with one model in memory it was off while an images model had to load beside the job's).
    #[test]
    fn view_image_is_on_once_arcs_models_have_their_projectors() {
        let dir = scratch("view-image");
        let mut p = probe(&dir);
        assert_eq!(find(&payload(&p), "view_image")["state"], "active");
        p.vision_models = Some(vec![]);
        let row = find(&payload(&p), "view_image").clone();
        assert_eq!(row["state"], "unavailable", "{row}");
        assert!(row["reason"].as_str().unwrap().contains("proiettore"), "{row}");
        p.vision_models = None;
        assert_eq!(find(&payload(&p), "view_image")["state"], "unavailable");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Words the page said that are not true today: the host verifies nothing (founder, 2026-11-25), the
    /// job's terminal is the Mac's own by default (2026-11-30), and the English command is /forget.
    #[test]
    fn the_rows_say_nothing_the_host_no_longer_does() {
        let dir = scratch("wording");
        let p = probe(&dir);
        for english in [false, true] {
            let shown = if english { earendel_i18n::in_english(|| payload(&p)) } else { payload(&p) };
            let text = |id: &str| find(&shown, id)["description"].as_str().unwrap().to_lowercase();
            for word in ["verific", "verified"] {
                assert!(!text("skill_learning").contains(word), "{}", text("skill_learning"));
            }
            assert!(!text("job_command").contains("sandbox"), "{}", text("job_command"));
            for word in ["controllato", "controlled"] {
                assert!(!text("start_project").contains(word), "{}", text("start_project"));
            }
            if english {
                assert!(text("learn_source").contains("/forget") && !text("learn_source").contains("/dimentica"), "{}", text("learn_source"));
            }
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("earendel-capabilities-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn find<'a>(payload: &'a Value, id: &str) -> &'a Value {
        payload["groups"].as_array().unwrap().iter().flat_map(|g| g["tools"].as_array().unwrap()).find(|t| t["id"] == id).unwrap()
    }

    #[test]
    fn every_tool_registered_for_arc_is_on_the_page() {
        let chat = crate::chat_agent::payload(&json!([]), &json!("qwen3.5:9b"), false, &json!(false)).unwrap();
        let chat: BTreeSet<String> = names(&chat["tools"]).into_iter().collect();
        assert!(chat.contains("start_project") && chat.len() >= 4, "{chat:?}");
        use earendel_job::developer_tools as dt;
        let mut job: BTreeSet<String> = BTreeSet::new();
        for tools in [dt::tools().clone(), dt::no_shell_tools().clone(), dt::web_tools().clone(), dt::web_tool(), earendel_job::developer_subagent::tool().clone(), json!([earendel_job::person_questions::tool()]), json!([earendel_job::env_report::tool()]), json!([earendel_job::app_use::tool()])] {
            job.extend(names(&tools));
        }
        job.extend(dt::TOOL_ARGUMENTS.iter().chain(dt::WEB_TOOL_ARGUMENTS.iter()).map(|(n, _, _)| n.to_string()));
        assert!(job.contains("web_search") && job.contains("delegate") && job.contains("check_web"), "{job:?}");
        let listed_chat: BTreeSet<String> = ENTRIES.iter().flat_map(|e| e.chat.iter().map(|s| s.to_string())).collect();
        let listed_job: BTreeSet<String> = ENTRIES.iter().flat_map(|e| e.job.iter().map(|s| s.to_string())).collect();
        assert_eq!(chat.difference(&listed_chat).collect::<Vec<_>>(), Vec::<&String>::new(), "chat tools missing from the page");
        assert_eq!(job.difference(&listed_job).collect::<Vec<_>>(), Vec::<&String>::new(), "job tools missing from the page");
        // And nothing on the page claims a tool that is not registered.
        assert_eq!(listed_chat.difference(&chat).collect::<Vec<_>>(), Vec::<&String>::new());
        assert_eq!(listed_job.difference(&job).collect::<Vec<_>>(), Vec::<&String>::new());
    }

    /// The Node build the engine downloads lands in the toolchain pack, where the sandbox takes it
    /// first: the page finds it there too (it said «toolchain Node non installata» while jobs ran
    /// it), and while it downloads the row says how far, not just «not installed».
    #[test]
    fn the_node_row_sees_the_downloaded_build_and_its_download() {
        use std::os::unix::fs::PermissionsExt;
        let pack = scratch("pack");
        std::fs::create_dir_all(pack.join("node/bin")).unwrap();
        std::fs::write(pack.join("node/bin/node"), "#!/bin/sh\n").unwrap();
        std::fs::set_permissions(pack.join("node/bin/node"), std::fs::Permissions::from_mode(0o755)).unwrap();
        std::fs::write(pack.join("manifest.json"), r#"{"schema": 1, "tools": {"node": {"path": "node/bin/node", "bytes": 10}}}"#).unwrap();
        let home = scratch("home");
        let found = super::find_program_in(&pack, &home, "node").expect("the pack's node");
        assert_eq!(std::fs::canonicalize(found).unwrap(), std::fs::canonicalize(pack.join("node/bin/node")).unwrap());
        let dir = scratch("node-row");
        let row = |status: Value| {
            let mut p = probe(&dir);
            p.program = Box::new(|name| (name != "node").then(|| format!("/usr/bin/{name}")));
            p.downloads = status;
            find(&payload(&p), "toolchain_node").clone()
        };
        let none = row(json!({}));
        assert_eq!((none["state"].as_str(), none["reason"].as_str()), (Some("unavailable"), Some("toolchain Node non installata")));
        let going = row(json!({"node-toolchain": {"state": "downloading", "percent": 40}}));
        assert_eq!(going["reason"], "Node.js si sta scaricando (40%)");
        let failed = row(json!({"node-toolchain": {"state": "failed", "percent": 3}}));
        assert_eq!(failed["reason"], "download di Node.js non riuscito: Earendel riprova da solo");
        let _ = [pack, home, dir].map(std::fs::remove_dir_all);
    }

    /// The Rust row: the engine's Rust download (`rust-toolchain`) says how far while it is on its way,
    /// and with rustc in place but no Apple command line tools the person reads how to install them
    /// (only they can: xcode-select's licence), not «Rust toolchain not installed».
    #[test]
    fn the_rust_row_sees_its_download_and_the_missing_apple_tools() {
        let dir = scratch("rust-row");
        let row = |missing: &'static [&'static str], status: Value| {
            let mut p = probe(&dir);
            p.program = Box::new(move |name| (!missing.contains(&name)).then(|| format!("/usr/bin/{name}")));
            p.downloads = status;
            let row = find(&payload(&p), "toolchain_rust").clone();
            (row["state"].as_str().unwrap_or("").to_string(), row["reason"].as_str().unwrap_or("").to_string())
        };
        let no_rust: &[&str] = &["rustc", "cargo"];
        assert_eq!(row(no_rust, json!({})), ("unavailable".into(), "toolchain Rust non installata".into()));
        assert_eq!(row(no_rust, json!({"rust-toolchain": {"state": "downloading", "percent": 40}})).1, "Rust si sta scaricando (40%)");
        assert_eq!(row(no_rust, json!({"rust-toolchain": {"state": "paused", "percent": 7}})).1, "download di Rust in pausa (7%)");
        assert_eq!(row(no_rust, json!({"rust-toolchain": {"state": "failed", "percent": 3}})).1, "download di Rust non riuscito: Earendel riprova da solo");
        let apple = row(&["clang"], json!({}));
        assert_eq!(apple, ("unavailable".into(), "mancano gli strumenti da riga di comando di Apple: in Terminale scrivi xcode-select --install".into()));
        let english = earendel_i18n::in_english(|| row(&["clang"], json!({})).1);
        assert_eq!(english, "Apple's command line tools are missing: run xcode-select --install in Terminal");
        assert_eq!(row(&[], json!({})), ("active".into(), String::new()));
        // A Mac with neither (the first-install case): the download and, at once, what only the person can do.
        let neither = row(&["rustc", "cargo", "clang"], json!({"rust-toolchain": {"state": "downloading", "percent": 40}})).1;
        assert_eq!(neither, "Rust si sta scaricando (40%); mancano gli strumenti da riga di comando di Apple: in Terminale scrivi xcode-select --install");
        let english = earendel_i18n::in_english(|| row(&["rustc", "cargo", "clang"], json!({})).1);
        assert_eq!(english, "Rust toolchain not installed; Apple's command line tools are missing: run xcode-select --install in Terminal");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// clang is found where the sandbox finds it (`xcrun --find clang`): /usr/bin/clang is on every
    /// Mac, also without Apple's command line tools, where it only opens the installer.
    #[test]
    fn clang_is_found_through_xcrun_as_the_sandbox_does() {
        let (pack, home) = (scratch("clang-pack"), scratch("clang-home"));
        let xcrun = std::process::Command::new("/usr/bin/xcrun").args(["--find", "clang"]).env("PATH", "/usr/bin:/bin").output().ok()
            .filter(|o| o.status.success()).map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string()).filter(|p| std::path::Path::new(p).is_file());
        assert_eq!(super::find_program_in(&pack, &home, "clang"), xcrun);
        let _ = [pack, home].map(std::fs::remove_dir_all);
    }

    #[test]
    fn the_payload_groups_every_row_with_place_network_and_state() {
        let dir = scratch("payload");
        let payload = payload(&probe(&dir));
        let titles: Vec<&str> = payload["groups"].as_array().unwrap().iter().map(|g| g["title"].as_str().unwrap()).collect();
        assert_eq!(titles, ["File e documenti", "Codice e build", "Web", "Visione e media", "Memoria e skill", "Agenti", "Regole del lavoro"]);
        let count: usize = payload["groups"].as_array().unwrap().iter().map(|g| g["tools"].as_array().unwrap().len()).sum();
        assert_eq!(count, ENTRIES.len());
        for group in payload["groups"].as_array().unwrap() {
            for row in group["tools"].as_array().unwrap() {
                assert!(["chat", "projects", "both"].contains(&row["where"].as_str().unwrap()), "{row}");
                assert!(["active", "off", "unavailable"].contains(&row["state"].as_str().unwrap()), "{row}");
                assert_eq!(row["state"] == "unavailable", row["reason"].is_string(), "{row}");
                assert!(!row["description"].as_str().unwrap().is_empty());
            }
        }
        let web = find(&payload, "web_search");
        assert_eq!((web["where"].as_str(), web["internet"].as_bool(), web["state"].as_str(), web["switch"].as_bool()), (Some("both"), Some(true), Some("active"), Some(false)));
        assert_eq!(find(&payload, "start_project")["where"], "chat");
        assert_eq!(find(&payload, "edit_files")["where"], "projects");
        assert_eq!(find(&payload, "toolchain_go")["reason"], "toolchain Go non installata");
        assert_eq!(find(&payload, "toolchain_rust")["state"], "active");
        assert_eq!(find(&payload, "vision")["state"], "active", "Arc Light reads pictures with its projector");
        assert_eq!(find(&payload, "dictation")["state"], "unavailable");
        assert_eq!((find(&payload, "delegate")["state"].as_str(), find(&payload, "delegate")["switch"].as_bool()), (Some("active"), Some(true)),
                   "subagents are on by default and can be turned off");
        assert_eq!(payload["models"].as_array().map(Vec::len), Some(4), "the engine's models on disk");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn without_ollama_the_models_are_unknown_and_vision_says_why() {
        let dir = scratch("ollama");
        let mut p = probe(&dir);
        p.models = None;
        p.engine = None;
        p.vision_models = None;
        let payload = payload(&p);
        assert_eq!(payload["models"], Value::Null);
        assert_eq!(find(&payload, "vision")["reason"], "il motore dei modelli non risponde");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn web_search_has_no_switch_and_off_only_shows_the_environment() {
        let dir = scratch("web");
        let mut p = probe(&dir);
        assert_eq!(set_switch(&p, "web_search", false), Err((404, "no_switch")));
        assert!(!dir.join("developer-settings.json").exists());
        p.env = Box::new(|name| (name == "EARENDEL_WEB").then(|| "off".to_string()));
        let payload = payload(&p);
        assert_eq!(find(&payload, "web_search")["state"], "off");
        assert_eq!(find(&payload, "web_search")["switch"], false);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_skill_learning_switch_writes_the_setting_and_keeps_the_rest() {
        let dir = scratch("switch");
        let p = probe(&dir);
        let file = dir.join("developer-settings.json");
        std::fs::write(&file, r#"{"engine": "plan"}"#).unwrap();
        assert_eq!(find(&payload(&p), "skill_learning")["switch"], true);
        let row = set_switch(&p, "skill_learning", false).unwrap();
        assert_eq!(row["state"], "off");
        let saved: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
        assert_eq!(saved, json!({"engine": "plan", "skill_learning": false}));
        // The job reads it the same way (developer_skill_learning::enabled: off only on false).
        assert!(!skill_learning_setting(&file));
        assert_eq!(crate::developer_settings::engine_at(Ok(file.clone())).unwrap(), "plan");
        assert_eq!(set_switch(&p, "skill_learning", true).unwrap()["state"], "active");
        let saved: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
        assert_eq!(saved, json!({"engine": "plan"}));
        for id in ["write_diagnostics", "web_search", "nothing"] {
            assert_eq!(set_switch(&p, id, false), Err((404, "no_switch")), "{id}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Subagents (2026-10-30, final5 live test: never used because nothing turned them on): on by
    /// default, off only with `"delegate": false`, which the switch writes and the job reads.
    #[test]
    fn the_subagents_switch_is_on_by_default_and_persists() {
        let dir = scratch("delegate");
        let p = probe(&dir);
        let file = dir.join("developer-settings.json");
        assert!(crate::developer_settings::delegate_at(&file), "no settings file: on");
        std::fs::write(&file, r#"{"engine": "tools", "skill_learning": false}"#).unwrap();
        let (code, row) = answer(&p, "POST", "/earendel/capabilities/delegate", br#"{"on": false}"#);
        assert_eq!((code, row["state"].as_str(), row["switch"].as_bool()), (200, Some("off"), Some(true)));
        let saved: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
        assert_eq!(saved, json!({"engine": "tools", "skill_learning": false, "delegate": false}), "the other settings stay");
        assert!(!crate::developer_settings::delegate_at(&file));
        assert_eq!(find(&payload(&p), "delegate")["state"], "off", "the page reads it back");
        assert_eq!(find(&payload(&p), "web_search")["state"], "active", "web search stays on");
        assert_eq!(set_switch(&p, "delegate", true).unwrap()["state"], "active");
        let saved: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
        assert_eq!(saved, json!({"engine": "tools", "skill_learning": false}));
        assert!(crate::developer_settings::delegate_at(&file));
        std::fs::write(&file, "not json").unwrap();
        assert!(crate::developer_settings::delegate_at(&file), "a damaged file means the default");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 2026-12-09: one switch per family of the host's steering, on by default and written as
    /// `"rule_…": false`, read back by the job's settings (developer_settings::rules_at); the brief and
    /// the small toolset, off by default, write their own keys; an environment variable that decides
    /// (bench runs) shows its state without a switch.
    #[test]
    fn the_rule_switches_write_what_the_job_reads() {
        use earendel_job::harness_rules::{Family, Rules};
        let dir = scratch("rules");
        let p = probe(&dir);
        let file = dir.join("developer-settings.json");
        std::fs::write(&file, r#"{"engine": "tools", "delegate": false}"#).unwrap();
        let page = payload(&p);
        for family in Family::ALL {
            let row = find(&page, family.key());
            assert_eq!((row["state"].as_str(), row["switch"].as_bool(), row["where"].as_str()), (Some("active"), Some(true), Some("projects")), "{family:?}");
        }
        for id in ["brief", "small_toolset"] {
            assert_eq!((find(&page, id)["state"].as_str(), find(&page, id)["switch"].as_bool()), (Some("off"), Some(true)), "{id}");
        }
        let (code, row) = answer(&p, "POST", "/earendel/capabilities/rule_stop_rules", br#"{"on": false}"#);
        assert_eq!((code, row["state"].as_str()), (200, Some("off")));
        assert_eq!(crate::developer_settings::rules_at(&file, None), Rules::ALL_ON.with(Family::StopRules, false), "the job reads it");
        set_switch(&p, "brief", true).unwrap();
        set_switch(&p, "small_toolset", true).unwrap();
        let saved: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
        assert_eq!(saved, json!({"engine": "tools", "delegate": false, "rule_stop_rules": false, "brief": true, "toolset": "small"}), "the other settings stay");
        assert_eq!((crate::developer_settings::brief_at(&file), crate::developer_settings::small_toolset_at(&file)), (Some(true), Some(true)));
        for id in ["rule_stop_rules", "brief", "small_toolset"] {
            set_switch(&p, id, if id == "rule_stop_rules" { true } else { false }).unwrap();
        }
        let saved: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
        assert_eq!(saved, json!({"engine": "tools", "delegate": false}), "back to the defaults");
        assert_eq!(crate::developer_settings::rules_at(&file, None), Rules::ALL_ON);
        // The bench's environment decides: shown, not offered.
        let mut q = probe(&dir);
        q.env = Box::new(|name| (name == earendel_job::harness_rules::ENV).then(|| "all".to_string()));
        let page = payload(&q);
        let row = find(&page, "rule_host_notes");
        assert_eq!((row["state"].as_str(), row["switch"].as_bool()), (Some("off"), Some(false)));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 2026-12-10 (founder): «Usare le app che costruisce» is on by default, a switch that writes
    /// `false` and takes it away; off the job does not get it; at a fenced terminal or without the
    /// driver it is unavailable, and a missing macOS permission is said beside an active row.
    #[test]
    fn use_app_is_on_by_default_and_says_what_it_lacks() {
        use earendel_job::app_use::Grants;
        let dir = scratch("use-app");
        let p = probe(&dir);
        let file = dir.join("developer-settings.json");
        std::fs::write(&file, r#"{"engine": "tools"}"#).unwrap();
        assert!(SWITCHES.contains(&"use_app") && !DEFAULT_OFF.contains(&"use_app"));
        let row = find(&payload(&p), "use_app").clone();
        assert_eq!((row["switch"].as_bool(), row["where"].as_str(), row["tools"].clone()), (Some(true), Some("projects"), json!(["use_app"])), "{row}");
        assert!(crate::developer_settings::use_app_for_job(None, &file), "on with no key");
        assert_eq!(set_switch(&p, "use_app", false).unwrap()["state"], "off");
        let saved: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
        assert_eq!(saved, json!({"engine": "tools", "use_app": false}), "off writes false, the rest stays");
        assert!(!crate::developer_settings::use_app_for_job(None, &file) && !crate::developer_settings::job_switches(&file).use_app || std::env::var(earendel_job::app_use::SWITCH).is_ok(), "the job reads it");
        set_switch(&p, "use_app", true).unwrap();
        assert_eq!(serde_json::from_str::<Value>(&std::fs::read_to_string(&file).unwrap()).unwrap(), json!({"engine": "tools"}), "on takes the key away");

        let all = Grants { accessibility: true, screen_recording: true };
        assert_eq!(use_app_row(false, "open", true, all), (json!("off"), None));
        assert_eq!(use_app_row(true, "open", true, all), (json!("active"), None));
        assert_eq!(use_app_row(true, "protected", true, all).0, json!("unavailable"));
        assert_eq!(use_app_row(true, "open", false, all).0, json!("unavailable"));
        for english in [false, true] {
            let (state, reason) = earendel_i18n::in_language(english, || use_app_row(true, "open", true, Grants { accessibility: false, screen_recording: true }));
            assert_eq!(state, json!("active"), "it still launches and takes screenshots");
            assert!(reason.unwrap().contains(if english { "Accessibility" } else { "Accessibilità" }));
            let shown = earendel_i18n::in_language(english, || payload(&p));
            assert_eq!(find(&shown, "use_app")["title"].as_str().unwrap(), if english { "Use the apps it builds" } else { "Usare le app che costruisce" });
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 2026-12-10 (founder): «Provare il lavoro come una persona» (the self-check instruction) is on by
    /// default, a switch that writes `false` and takes it away, and the job reads it.
    #[test]
    fn self_check_is_on_by_default_and_the_job_reads_it() {
        let dir = scratch("self-check");
        let p = probe(&dir);
        let file = dir.join("developer-settings.json");
        std::fs::write(&file, r#"{"engine": "tools"}"#).unwrap();
        let key = earendel_job::self_check::KEY;
        assert!(SWITCHES.contains(&key) && !DEFAULT_OFF.contains(&key));
        let env_set = std::env::var(earendel_job::self_check::SWITCH).is_ok();
        let row = find(&payload(&p), key).clone();
        assert!(row["switch"].as_bool() == Some(true) || env_set, "{row}");
        assert!(crate::developer_settings::job_switches(&file).self_check || env_set, "on with no key");
        assert_eq!(set_switch(&p, key, false).unwrap()["state"], "off");
        let saved: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
        assert_eq!(saved, json!({"engine": "tools", "self_check": false}), "off writes false, the rest stays");
        assert!(!crate::developer_settings::job_switches(&file).self_check || env_set, "the job reads it");
        set_switch(&p, key, true).unwrap();
        assert_eq!(serde_json::from_str::<Value>(&std::fs::read_to_string(&file).unwrap()).unwrap(), json!({"engine": "tools"}), "on takes the key away");
        for english in [false, true] {
            let shown = earendel_i18n::in_language(english, || payload(&p));
            assert_eq!(find(&shown, key)["title"].as_str().unwrap(), if english { "Try the work as a person would" } else { "Provare il lavoro come una persona" });
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Study 2026-12-08: «Segnalazione problemi d'ambiente» and «Mostra turno e tempo al modello» are
    /// off by default; their switch writes `true` and takes it away, the job reads what the page wrote,
    /// and a variable set for the host (the bench's) decides and leaves no switch.
    #[test]
    fn the_default_off_switches_write_true_and_the_job_reads_it() {
        let dir = scratch("off-by-default");
        let mut p = probe(&dir);
        let file = dir.join("developer-settings.json");
        std::fs::write(&file, r#"{"engine": "tools", "delegate": false}"#).unwrap();
        for id in ["env_report", "turn_clock", "web_data"] {
            assert!(DEFAULT_OFF.contains(&id), "{id}");
            assert!(SWITCHES.contains(&id), "{id}");
            let row = find(&payload(&p), id).clone();
            assert_eq!((row["state"].as_str(), row["switch"].as_bool(), row["where"].as_str()), (Some("off"), Some(true), Some("projects")), "{id}: off by default");
            let (code, row) = answer(&p, "POST", &format!("/earendel/capabilities/{id}"), br#"{"on": true}"#);
            assert_eq!((code, row["state"].as_str()), (200, Some("active")), "{id}");
            assert!(crate::developer_settings::switch_on_at(&file, id), "{id}: the job reads it");
            let saved: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
            assert_eq!((saved["engine"].as_str(), saved["delegate"].as_bool(), saved[id].as_bool()), (Some("tools"), Some(false), Some(true)), "{id}: the other settings stay");
            assert_eq!(set_switch(&p, id, false).unwrap()["state"], "off");
            assert!(!crate::developer_settings::switch_on_at(&file, id) && serde_json::from_str::<Value>(&std::fs::read_to_string(&file).unwrap()).unwrap().get(id).is_none(), "{id}: off takes the key away");
        }
        assert_eq!(find(&payload(&p), "env_report")["tools"], json!(["report_environment"]));
        p.env = Box::new(|name| (name == earendel_job::env_report::TURN_CLOCK_SWITCH).then(|| "1".to_string()));
        let row = find(&payload(&p), "turn_clock").clone();
        assert_eq!((row["state"].as_str(), row["switch"].as_bool()), (Some("active"), Some(false)), "the variable decides");
        assert_eq!(find(&payload(&p), "env_report")["switch"], true);
        for english in [false, true] {
            let shown = earendel_i18n::in_language(english, || payload(&p));
            let title = find(&shown, "env_report")["title"].as_str().unwrap().to_string();
            assert_eq!(title, if english { "Environment problem reports" } else { "Segnalazione problemi d'ambiente" });
            let title = find(&shown, "turn_clock")["title"].as_str().unwrap().to_string();
            assert_eq!(title, if english { "Show turn and time to the model" } else { "Mostra turno e tempo al modello" });
            let row = find(&shown, "web_data").clone();
            assert_eq!(row["title"].as_str().unwrap(), if english { "Web pages as data" } else { "Pagine web come dati" });
            assert!(row["description"].as_str().unwrap().starts_with(if english { "In the job's instructions, web pages" } else { "Nelle istruzioni del lavoro anche le pagine web" }), "{row}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_route_answers_the_page_and_switches_only_with_a_boolean() {
        let dir = scratch("route");
        let p = probe(&dir);
        let (code, page) = answer(&p, "GET", "/earendel/capabilities", b"");
        assert_eq!((code, page["groups"].as_array().map(Vec::len)), (200, Some(7)), "six groups of tools and the job's rules");
        assert_eq!(answer(&p, "POST", "/earendel/capabilities/skill_learning", b"{}").0, 400);
        assert_eq!(answer(&p, "POST", "/earendel/capabilities/skill_learning", br#"{"on": "no"}"#).0, 400);
        let (code, row) = answer(&p, "POST", "/earendel/capabilities/skill_learning", br#"{"on": false}"#);
        assert_eq!((code, row["state"].as_str()), (200, Some("off")));
        assert_eq!(answer(&p, "POST", "/earendel/capabilities/web_search", br#"{"on": false}"#).0, 404);
        assert_eq!(answer(&p, "DELETE", "/earendel/capabilities", b"").0, 404);
        assert_eq!(answer(&p, "POST", "/earendel/capabilities/", br#"{"on": false}"#).0, 404);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn only_the_native_app_may_call() {
        use crate::web_search::Caller;
        let app = || Caller { host: "127.0.0.1:47321".into(), authorization: "Bearer abc".into(), ..Caller::default() };
        assert_eq!(refusal(&app()), None);
        assert_eq!(refusal(&Caller { fetch_site: "none".into(), ..app() }), None);
        assert_eq!(refusal(&Caller { origin: "https://evil.example".into(), ..app() }), Some("browser_origin"));
        assert_eq!(refusal(&Caller { fetch_site: "cross-site".into(), ..app() }), Some("browser_origin"));
        assert_eq!(refusal(&Caller { fetch_site: "same-origin".into(), ..app() }), Some("browser_origin"));
        assert_eq!(refusal(&Caller { host: "evil.example".into(), ..app() }), Some("host"));
        assert_eq!(refusal(&Caller { authorization: "".into(), ..app() }), Some("bearer_required"));
        assert_eq!(refusal(&Caller { authorization: "Bearer  ".into(), ..app() }), Some("bearer_required"));
    }

    #[test]
    fn the_environment_switch_wins_and_hides_the_toggle() {
        let dir = scratch("forced");
        let mut p = probe(&dir);
        p.env = Box::new(|name| (name == "EARENDEL_SKILL_LEARNING").then(|| "0".to_string()));
        let payload = payload(&p);
        assert_eq!((find(&payload, "skill_learning")["state"].as_str(), find(&payload, "skill_learning")["switch"].as_bool()), (Some("off"), Some(false)));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn learning_from_a_manual_works_in_chat_and_follows_the_learning_setting() {
        let dir = scratch("learn-source");
        let p = probe(&dir);
        let shown = payload(&p);
        let row = find(&shown, "learn_source");
        assert_eq!((row["where"].as_str(), row["state"].as_str(), row["switch"].as_bool()), (Some("chat"), Some("active"), Some(false)));
        set_switch(&p, "skill_learning", false).unwrap();
        assert_eq!(find(&payload(&p), "learn_source")["state"], "off", "one setting for both");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// This Mac's real answer, for the page's renders: `EARENDEL_CAPABILITIES_OUT=file cargo test
    /// -p earendel-host --lib capabilities::tests::this_macs_answer -- --ignored`.
    #[test]
    #[ignore]
    fn this_macs_answer() {
        let answer = payload(&this_mac());
        if let Ok(path) = std::env::var("EARENDEL_CAPABILITIES_OUT") {
            std::fs::write(path, serde_json::to_string_pretty(&answer).unwrap()).unwrap();
        }
    }

    /// The state and reason of the row `id` for `p`.
    fn check_of(p: &Probe, id: &str) -> (Value, Option<String>) {
        evaluate(ENTRIES.iter().find(|e| e.id == id).expect("a row"), p)
    }

    /// Dictation and the voice conversation follow the engine's voice manifest (`voice/voice.json`
    /// beside the engine, speech::sides), with no Open WebUI folder: the new chat has none, and the
    /// page said «chat non integrata» for a Mac that ships the voice (coordinator, 2026-12-04).
    #[test]
    fn dictation_and_voice_chat_follow_the_engines_voice_manifest() {
        let dir = scratch("dictation");
        let voice = dir.join("voice");
        std::fs::create_dir_all(&voice).unwrap();
        let mut p = probe(&dir);
        p.voice = crate::chat_v1::speech::sides_in(&voice);
        assert_eq!(check_of(&p, "dictation").1.as_deref(), Some("modello vocale non incluso"));
        assert_eq!(check_of(&p, "voice_chat").1.as_deref(), Some("modello vocale non incluso"));
        std::fs::write(voice.join("voice.json"), r#"{"stt": {"program": "bin/whisper-server", "args": []}}"#).unwrap();
        p.voice = crate::chat_v1::speech::sides_in(&voice);
        assert_eq!(check_of(&p, "dictation"), (json!("active"), None));
        assert_eq!(check_of(&p, "voice_chat").1.as_deref(), Some("modello vocale non incluso"), "no voice to answer with");
        std::fs::write(voice.join("voice.json"), r#"{"stt": {"program": "a"}, "tts": {"program": "b"}}"#).unwrap();
        p.voice = crate::chat_v1::speech::sides_in(&voice);
        assert_eq!(check_of(&p, "voice_chat"), (json!("active"), None));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
