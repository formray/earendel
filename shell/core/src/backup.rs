//! Settings › Memory and backup (N12.27): the copy and the restore are `earendel-setup backup native`
//! and `earendel-setup backup restore ARCHIVE [KEYFILE]` (host/crates/setup/src/native_backup.rs), as
//! in the Swift app (`EarendelWindow.swift` makeBackup, restoreBackup, restore; `Workspace.swift`
//! backupSummary, restoreOutcome). Here: what their output means and every text the shell shows, in
//! the app's language. Setup writes its own messages in Italian: [`setup_text`] gives the English of
//! the ones the Swift app knew (`SetupModel.swift` setupText), an unknown line stays as it came.

use std::path::{Path, PathBuf};

/// The archives the restore panel offers (`.gpg`: a 0.3.0 copy, explained, never restored here).
pub const EXTENSIONS: [&str; 2] = ["earendel-backup", "gpg"];

/// Where copies are made: `~/Library/Application Support/Earendel/backups` (setup's `support_dir`).
pub fn backups_dir(home: &Path) -> PathBuf {
    home.join("Library/Application Support/Earendel/backups")
}

/// The newest copy's file name among `(name, modified seconds)` (the Swift `latestBackup`).
pub fn latest(files: &[(String, u64)]) -> Option<String> {
    files.iter().filter(|(n, _)| EXTENSIONS.iter().any(|e| n.ends_with(&format!(".{e}")))).max_by_key(|(_, t)| *t).map(|(n, _)| n.clone())
}

/// A question: title, text, the button that acts and the one that keeps things as they are.
#[derive(Debug, PartialEq)]
pub struct Prompt {
    pub title: String,
    pub text: String,
    pub act: &'static str,
    pub keep: &'static str,
}

fn l(english: bool, it: &str, en: &str) -> String {
    if english { en } else { it }.to_string()
}

fn cancel(english: bool) -> &'static str {
    if english {
        "Cancel"
    } else {
        "Annulla"
    }
}

/// «Making a backup.»: what is copied, what is not (`earendel-setup backup left-out`'s lines) and the
/// latest copy.
pub fn backup_prompt(left_out: &[String], latest: Option<&str>, english: bool) -> Prompt {
    let mut text = l(
        english,
        "Copio la chat, i progetti, la memoria di Arc e le impostazioni in un archivio cifrato in Application Support/Earendel/backups. La chat resta aperta.",
        "I copy the chats, the projects, Arc’s memory and the settings into an encrypted archive in Application Support/Earendel/backups. The chat stays open.",
    );
    if !left_out.is_empty() {
        text += &l(english, "\n\nNon copio:", "\n\nNot copied:");
        for line in left_out {
            text += &format!("\n• {}", setup_text(line, english));
        }
    }
    if let Some(latest) = latest {
        text += &if english { format!("\n\nLatest backup: {latest}") } else { format!("\n\nUltima copia: {latest}") };
    }
    Prompt { title: l(english, "Faccio una copia.", "Making a backup."), text, act: if english { "Continue" } else { "Continua" }, keep: cancel(english) }
}

/// What the copy said (`backupSummary`): `path` is the archive when it was made.
#[derive(Debug, PartialEq)]
pub struct Summary {
    pub ok: bool,
    pub title: String,
    pub detail: String,
    pub path: Option<String>,
}

/// `status`: the exit code (None: the program could not run); `output`: stdout and stderr.
pub fn summary(status: Option<i32>, output: &str, english: bool) -> Summary {
    let lines: Vec<&str> = output.lines().map(str::trim).collect();
    let Some(status) = status else {
        return Summary { ok: false, title: l(english, "Manca il programma della copia.", "The backup program is missing."), detail: String::new(), path: None };
    };
    if status != 0 {
        let title = lines.iter().rev().find(|l| !l.is_empty()).map(|l| setup_text(l, english)).unwrap_or_else(|| l(english, "La copia non è riuscita.", "The backup did not finish."));
        return Summary { ok: false, title, detail: String::new(), path: None };
    }
    let value = |prefix: &str| lines.iter().find_map(|l| l.strip_prefix(prefix)).map(str::trim);
    let path = value("backup:").map(str::to_string);
    let name = path.as_deref().map(|p| Path::new(p).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| p.to_string()));
    let title = match name {
        Some(n) => format!("{}{n}", l(english, "Copia fatta: ", "Backup finished: ")),
        None => l(english, "Copia fatta.", "Backup finished."),
    };
    let skipped: usize = value("skipped:").and_then(|v| v.parse().ok()).unwrap_or(0);
    let detail = match skipped {
        0 => String::new(),
        1 => l(english, "1 file non copiato: collegamento, file speciale o file sparito durante la copia.", "1 file was not copied: it was a link, a special file or a file that disappeared during the backup."),
        n if english => format!("{n} files not copied: links, special files or files that went away during the copy."),
        n => format!("{n} file non copiati: collegamenti, file speciali o file spariti durante la copia."),
    };
    Summary { ok: true, title, detail, path }
}

/// What `backup restore` answered (`RestoreOutcome`; exit 3: the key of the Mac that made it).
#[derive(Debug, PartialEq)]
pub enum Outcome {
    Restored { files: usize, aside: String, key_installed: bool },
    NeedsKey(String),
    /// `services_stopped`: setup had stopped the host and the chat (`services: stopped`): the shell
    /// starts them again. Everything it moved is back.
    Failed { message: String, services_stopped: bool },
}

/// The message is setup's own line (Italian), shown through [`setup_text`].
pub fn outcome(status: Option<i32>, output: &str) -> Outcome {
    let all: Vec<&str> = output.lines().map(str::trim).collect();
    let services_stopped = all.contains(&"services: stopped");
    let lines: Vec<&str> = all.into_iter().filter(|l| *l != "services: stopped").collect();
    let value = |prefix: &str| lines.iter().find_map(|l| l.strip_prefix(prefix)).map(str::trim);
    let reason = lines.iter().rev().find(|l| !l.is_empty()).map(|l| l.to_string()).unwrap_or_default();
    match status {
        Some(0) => match (value("restored:").and_then(|v| v.split(' ').next()?.parse().ok()), value("aside:")) {
            (Some(files), Some(aside)) => Outcome::Restored { files, aside: aside.to_string(), key_installed: value("key:") == Some("installed") },
            _ => Outcome::Failed { message: "Il ripristino non è riuscito.".into(), services_stopped },
        },
        Some(3) => Outcome::NeedsKey(if reason.is_empty() { "Scegli il file backup.key del Mac che ha fatto la copia.".into() } else { reason }),
        Some(_) if !reason.is_empty() => Outcome::Failed { message: reason, services_stopped },
        Some(_) => Outcome::Failed { message: "Il ripristino non è riuscito.".into(), services_stopped },
        None => Outcome::Failed { message: "Manca il programma della copia.".into(), services_stopped: false },
    }
}

/// A 0.3.0 copy (`.tar.gpg`): restored on a recovery Mac, never here.
pub fn is_legacy(name: &str) -> bool {
    name.to_lowercase().ends_with(".tar.gpg")
}

const LEGACY: &str = "Su un Mac di recupero con Docker, GnuPG ed Earendel 0.3.0 avviato, apri in Terminale ~/Library/Application Support/Earendel, metti lì il backup.key originale e un file VERSION contenente 0.3.0, esegui ./scripts/restore.sh --yes con il percorso completo della copia e apri Earendel 0.3.1 con Docker attivo per importare le conversazioni; impostazioni, allegati e indici dei documenti restano nell’installazione 0.3.0.";

/// What the restore says about a 0.3.0 copy (title, text).
pub fn legacy(english: bool) -> (String, String) {
    (l(english, "Ripristina una copia", "Restore a copy"), setup_text(LEGACY, english))
}

/// The restore panel's and the key panel's lines.
pub fn choose_copy(english: bool) -> String {
    l(english, "Scegli la copia da ripristinare.", "Choose the copy to restore.")
}
pub fn choose_key(english: bool) -> String {
    l(english, "Scegli il file backup.key del Mac che ha fatto la copia.", "Choose the backup.key file of the Mac that made the copy.")
}

/// «Restore this copy?» (`working`: Arc has running work, which the restore stops).
pub fn restore_prompt(archive_name: &str, working: bool, english: bool) -> Prompt {
    let mut text = if english {
        format!("Chats, projects, Arc’s memory and settings go back to how they are in {archive_name}. What is there now is not deleted: I move it to Application Support/Earendel/backups. Earendel stops the chat, restores the copy and opens again.")
    } else {
        format!("Chat, progetti, memoria di Arc e impostazioni tornano come in {archive_name}. Quello che c’è adesso non si cancella: lo sposto in Application Support/Earendel/backups. Earendel ferma la chat, ripristina la copia e si riapre.")
    };
    if working {
        text += &l(english, "\n\nArc sta ancora lavorando: il ripristino ferma il lavoro in corso.", "\n\nArc is still working: restoring the backup stops the running job.");
    }
    Prompt { title: l(english, "Ripristino questa copia?", "Restore this copy?"), text, act: if english { "Restore" } else { "Ripristina" }, keep: cancel(english) }
}

/// The restored copy (title, text, button): Earendel opens again after it.
pub fn restored(files: usize, aside: &str, key_installed: bool, english: bool) -> (String, String, &'static str) {
    let mut text = match (files, english) {
        (1, true) => format!("1 file was restored from the backup. The previous content is in {aside}."),
        (1, false) => format!("1 file tornato come nella copia. Quello che c’era prima è in {aside}."),
        (n, true) => format!("{n} files are back as they were in the copy. What was there before is in {aside}."),
        (n, false) => format!("{n} file tornati come nella copia. Quello che c’era prima è in {aside}."),
    };
    if key_installed {
        text += &l(english, " La chiave che hai scelto è ora la chiave delle copie di questo Mac.", " The key you chose is now the key of this Mac’s copies.");
    }
    text += &l(english, "\n\nEarendel si riapre adesso.", "\n\nEarendel opens again now.");
    (l(english, "Copia ripristinata.", "Copy restored."), text, if english { "Open again" } else { "Riapri" })
}

/// «This copy needs its key.»: the act button opens the key panel.
pub fn needs_key(message: &str, english: bool) -> Prompt {
    Prompt {
        title: l(english, "Serve la chiave di questa copia.", "This copy needs its key."),
        text: setup_text(message, english),
        act: if english { "Choose the key…" } else { "Scegli la chiave…" },
        keep: cancel(english),
    }
}

/// The restore did not happen (title, text).
pub fn failed(message: &str, services_stopped: bool, english: bool) -> (String, String) {
    let mut text = setup_text(message, english);
    text += &l(english, "\n\nNon ho cambiato niente: chat, progetti e impostazioni sono come prima.", "\n\nNothing was changed: chats, projects and settings are as they were.");
    if services_stopped {
        text += &l(english, " Riavvio la chat.", " I am starting the chat again.");
    }
    (l(english, "Il ripristino non è riuscito.", "The restore did not succeed."), text)
}

/// The English of setup's backup lines (exact lines, then the two with values); Italian as it came.
pub fn setup_text(line: &str, english: bool) -> String {
    if !english {
        return line.to_string();
    }
    let known = [
        ("Questa copia non si apre con la chiave di questo Mac: è stata fatta su un altro Mac, o è danneggiata. Scegli il file backup.key del Mac che l'ha fatta.", "This copy does not open with this Mac’s key: it was made on another Mac, or it is damaged. Choose the backup.key file of the Mac that made it."),
        (LEGACY, "On a recovery Mac running Docker, GnuPG and Earendel 0.3.0, open ~/Library/Application Support/Earendel in Terminal, put the original backup.key and a VERSION file containing 0.3.0 there, run ./scripts/restore.sh --yes with the full archive path, then open Earendel 0.3.1 with Docker running to import the conversations; settings, attachments and document indexes stay in the 0.3.0 installation."),
        ("Questo file non è una copia di Earendel: scegli un file .earendel-backup.", "This file is not an Earendel copy: choose an .earendel-backup file."),
        ("Il servizio locale di Earendel non si è fermato: esci da Earendel e riprova il ripristino.", "Earendel’s local service did not stop: quit Earendel and try the restore again."),
        ("Una copia è già in corso.", "A copy is already running."),
        ("Il ripristino non è riuscito.", "The restore did not succeed."),
        ("Manca il programma della copia.", "The backup program is missing."),
        ("Scegli il file backup.key del Mac che ha fatto la copia.", "Choose the backup.key file of the Mac that made the copy."),
        // `backup left-out` (native_backup.rs left_out_lines).
        ("i modelli e gli strumenti scaricati: si scaricano di nuovo", "the models and the downloaded tools: they download again"),
        ("la chiave della copia, backup.key: tienila a parte, senza di lei la copia non si apre su un altro Mac", "the copy’s key, backup.key: keep it apart, without it the copy does not open on another Mac"),
        ("le chiavi e gli accessi di questo Mac (l'accesso a ChatGPT, le app approvate): si rifanno", "this Mac’s keys and sign-ins (the ChatGPT sign-in, the approved apps): they are made again"),
        ("i registri e le diagnosi", "the logs and the diagnostics"),
        ("cache e file che Earendel rifà a ogni avvio", "caches and files Earendel makes again at every start"),
        ("la vecchia chat in Docker, che l'avvio porta nella chat", "the earlier chat in Docker, which the start brings into the chat"),
    ];
    if let Some((_, en)) = known.iter().find(|(it, _)| *it == line) {
        return en.to_string();
    }
    if let Some(rest) = line.strip_prefix("La porta ").and_then(|r| r.strip_suffix("): chiudilo e riprova il ripristino.")) {
        if let Some((port, rest)) = rest.split_once(" è usata da un altro programma (") {
            if let Some((program, pid)) = rest.rsplit_once(", pid ") {
                return format!("Port {port} is used by another program ({program}, pid {pid}): quit it and try the restore again.");
            }
        }
    }
    if let Some(name) = line.strip_prefix("La copia è danneggiata: ").and_then(|r| r.strip_suffix(" non corrisponde al suo elenco dei file.")) {
        return format!("The copy is damaged: {name} does not match its list of files.");
    }
    line.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_copy_says_what_setup_answered() {
        let ok = summary(Some(0), "backup: /Users/p/Library/Application Support/Earendel/backups/earendel-20261204-101500.earendel-backup\nskipped: 2\n", true);
        assert_eq!(ok.title, "Backup finished: earendel-20261204-101500.earendel-backup");
        assert_eq!(ok.detail, "2 files not copied: links, special files or files that went away during the copy.");
        assert!(ok.ok && ok.path.as_deref().unwrap().ends_with(".earendel-backup"));
        assert_eq!(summary(Some(0), "backup: /b/x.earendel-backup\nskipped: 1", false).detail, "1 file non copiato: collegamento, file speciale o file sparito durante la copia.");
        assert_eq!(summary(Some(0), "backup: /b/x.earendel-backup\nskipped: 0", false).detail, "");
        let busy = summary(Some(1), "Una copia è già in corso.\n", true);
        assert_eq!((busy.ok, busy.title.as_str()), (false, "A copy is already running."), "setup's line, in the app's language");
        assert_eq!(summary(Some(1), "", false).title, "La copia non è riuscita.");
        assert_eq!(summary(None, "", true).title, "The backup program is missing.");
    }

    #[test]
    fn the_restore_says_what_setup_answered() {
        assert_eq!(
            outcome(Some(0), "restored: 42 files\naside: /b/before-restore-20261204-101500\nkey: installed\n"),
            Outcome::Restored { files: 42, aside: "/b/before-restore-20261204-101500".into(), key_installed: true }
        );
        assert_eq!(outcome(Some(0), "restored: 1 files\naside: /a\nkey: kept"), Outcome::Restored { files: 1, aside: "/a".into(), key_installed: false });
        assert!(matches!(outcome(Some(0), "something else"), Outcome::Failed { services_stopped: false, .. }), "a 0 without its lines is not a restore");
        let key = "Questa copia non si apre con la chiave di questo Mac: è stata fatta su un altro Mac, o è danneggiata. Scegli il file backup.key del Mac che l'ha fatta.";
        assert_eq!(outcome(Some(3), &format!("{key}\n")), Outcome::NeedsKey(key.into()));
        assert_eq!(
            outcome(Some(1), "services: stopped\nIl servizio locale di Earendel non si è fermato: esci da Earendel e riprova il ripristino.\n"),
            Outcome::Failed { message: "Il servizio locale di Earendel non si è fermato: esci da Earendel e riprova il ripristino.".into(), services_stopped: true }
        );
        assert_eq!(outcome(None, ""), Outcome::Failed { message: "Manca il programma della copia.".into(), services_stopped: false });
    }

    #[test]
    fn setups_italian_lines_are_shown_in_english() {
        assert_eq!(
            setup_text("La porta 47321 è usata da un altro programma (/Applications/Other.app/x --port 47321, pid 99), pid 4242): chiudilo e riprova il ripristino.", true),
            "Port 47321 is used by another program (/Applications/Other.app/x --port 47321, pid 99), pid 4242): quit it and try the restore again.",
            "the program's own text may hold «, pid»: the last one is the pid"
        );
        assert_eq!(setup_text("La copia è danneggiata: chat/webui.db non corrisponde al suo elenco dei file.", true), "The copy is damaged: chat/webui.db does not match its list of files.");
        assert_eq!(setup_text("i registri e le diagnosi", true), "the logs and the diagnostics");
        assert_eq!(setup_text("una riga nuova", true), "una riga nuova", "unknown: as it came");
        assert_eq!(setup_text("i registri e le diagnosi", false), "i registri e le diagnosi");
        let (_, legacy_en) = legacy(true);
        assert!(legacy_en.starts_with("On a recovery Mac"));
        assert!(is_legacy("earendel-2026.TAR.GPG") && !is_legacy("x.earendel-backup"));
    }

    #[test]
    fn the_questions_are_the_swift_apps() {
        let p = backup_prompt(&["i registri e le diagnosi".into()], Some("earendel-1.earendel-backup"), true);
        assert_eq!(p.title, "Making a backup.");
        assert!(p.text.ends_with("\n\nNot copied:\n• the logs and the diagnostics\n\nLatest backup: earendel-1.earendel-backup"), "{}", p.text);
        assert_eq!((p.act, p.keep), ("Continue", "Cancel"));
        let r = restore_prompt("a.earendel-backup", true, false);
        assert!(r.text.contains("come in a.earendel-backup") && r.text.ends_with("il ripristino ferma il lavoro in corso."));
        assert_eq!((r.act, r.keep), ("Ripristina", "Annulla"));
        assert!(!restore_prompt("a", false, true).text.contains("still working"));
        assert_eq!(restored(1, "/a", true, true).1, "1 file was restored from the backup. The previous content is in /a. The key you chose is now the key of this Mac’s copies.\n\nEarendel opens again now.");
        assert!(failed("Una copia è già in corso.", true, true).1.ends_with("as they were. I am starting the chat again."));
        assert_eq!(needs_key("x", true).act, "Choose the key…");
        assert_eq!(latest(&[("a.earendel-backup".into(), 5), ("b.earendel-backup".into(), 9), ("c.txt".into(), 99), ("d.tar.gpg".into(), 7)]), Some("b.earendel-backup".into()));
        assert_eq!(backups_dir(Path::new("/Users/p")), Path::new("/Users/p/Library/Application Support/Earendel/backups"));
    }
}
