use super::*;

struct Temp(PathBuf);

impl Temp {
    fn new() -> Temp {
        let path = std::env::temp_dir().join(format!("earendel-native-backup-{}", earendel_host::resident_model::io::uuid4_hex()));
        std::fs::create_dir_all(&path).unwrap();
        Temp(path.canonicalize().unwrap())
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

const SECRET: &str = "a line only the chat database holds";

/// A support folder as the native chat leaves it: SQLite in WAL mode with an open writer,
/// Chroma, uploads, a model cache, projects with a link, the account file.
fn support(temp: &Path) -> (PathBuf, rusqlite::Connection) {
    let support = temp.join("Earendel");
    let chat = support.join("open-webui");
    std::fs::create_dir_all(chat.join("vector_db/0f3a")).unwrap();
    std::fs::create_dir_all(chat.join("uploads")).unwrap();
    std::fs::create_dir_all(chat.join("cache/embedding/models")).unwrap();
    std::fs::create_dir_all(support.join("Projects/p1/src")).unwrap();
    let db = rusqlite::Connection::open(chat.join("webui.db")).unwrap();
    db.execute_batch("PRAGMA journal_mode=WAL; CREATE TABLE chat (id INTEGER PRIMARY KEY, body TEXT);").unwrap();
    db.execute("INSERT INTO chat (body) VALUES (?1)", [SECRET]).unwrap();
    let chroma = rusqlite::Connection::open(chat.join("vector_db/chroma.sqlite3")).unwrap();
    chroma.execute_batch("CREATE TABLE embeddings (id TEXT); INSERT INTO embeddings VALUES ('e1');").unwrap();
    std::fs::write(chat.join("vector_db/0f3a/data_level0.bin"), vec![7u8; 5000]).unwrap();
    std::fs::write(chat.join("uploads/notes.txt"), "uploaded").unwrap();
    std::fs::write(chat.join("cache/embedding/models/huge.bin"), "re-creatable").unwrap();
    std::fs::write(chat.join("open-webui.pid"), "123\n").unwrap();
    std::fs::write(support.join("Projects/p1/src/main.py"), "print('ciao')\n").unwrap();
    std::os::unix::fs::symlink("/etc/hosts", support.join("Projects/p1/hosts")).unwrap();
    std::fs::write(support.join(".env"), "WEBUI_SECRET_KEY=s\n").unwrap();
    std::fs::write(support.join("engine.log"), "not part of the copy").unwrap();
    (support, db)
}

#[test]
fn encryption_round_trips_and_refuses_any_change() {
    let key = b"0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
    for size in [0, 1, CHUNK - 1, CHUNK, CHUNK + 1, 2 * CHUNK + 5] {
        let plain: Vec<u8> = (0..size).map(|i| (i % 251) as u8).collect();
        let mut sealed = Vec::new();
        encrypt(key, plain.as_slice(), &mut sealed).unwrap();
        let mut opened = Vec::new();
        decrypt(key, sealed.as_slice(), &mut opened).unwrap();
        assert_eq!(opened, plain, "size {size}");
        if size >= 64 {
            assert!(!sealed.windows(64).any(|w| w == &plain[..64]), "plaintext visible");
        }
        // One flipped bit anywhere, a cut at a chunk boundary, an extra byte, another key.
        for at in [0, MAGIC.len(), HEADER + 2, sealed.len() - 1] {
            let mut bad = sealed.clone();
            bad[at] ^= 1;
            assert!(decrypt(key, bad.as_slice(), &mut Vec::new()).is_err(), "flip at {at}, size {size}");
        }
        if size > CHUNK {
            let cut = HEADER + 4 + CHUNK + TAG;
            assert!(decrypt(key, &sealed[..cut], &mut Vec::new()).is_err(), "cut after the first chunk");
        }
        let mut longer = sealed.clone();
        longer.push(0);
        assert!(decrypt(key, longer.as_slice(), &mut Vec::new()).is_err());
        let other = b"fedcba9876543210fedcba9876543210fedcba9876543210fedcba9876543210";
        assert!(decrypt(other, sealed.as_slice(), &mut Vec::new()).is_err());
    }
}

#[test]
fn the_backup_copies_the_chat_the_projects_and_the_settings_encrypted() {
    let temp = Temp::new();
    let (support, writer) = support(&temp.0);
    // A row still in the WAL file, not yet in webui.db itself: the snapshot must include it.
    writer.execute("INSERT INTO chat (body) VALUES ('after the checkpoint')", []).unwrap();
    let archive = backup(&support, "20261030-101500").unwrap();
    assert_eq!(archive, support.join("backups/earendel-20261030-101500.earendel-backup"));
    assert_eq!(std::fs::metadata(&archive).unwrap().permissions().mode() & 0o777, 0o600);
    let key = std::fs::read_to_string(support.join("backup.key")).unwrap();
    assert_eq!(key.trim().len(), 64);
    assert_eq!(std::fs::metadata(support.join("backup.key")).unwrap().permissions().mode() & 0o777, 0o600);
    let sealed = std::fs::read(&archive).unwrap();
    assert!(!sealed.windows(SECRET.len()).any(|w| w == SECRET.as_bytes()), "the archive is encrypted");
    assert_eq!(std::fs::read_dir(support.join("backups")).unwrap().count(), 1, "no plaintext left behind");
    assert!(!support.join("backup.lock").exists());

    // webui.db, chroma.sqlite3, data_level0.bin, notes.txt, main.py, .env
    assert_eq!(verify(&archive, &support).unwrap(), 6);
    let dest = temp.0.join("restored");
    assert_eq!(extract(&archive, &support, &dest).unwrap(), 6);
    let root = dest.join("earendel");
    let copy = rusqlite::Connection::open(root.join("open-webui/webui.db")).unwrap();
    let bodies: Vec<String> = copy.prepare("SELECT body FROM chat ORDER BY id").unwrap().query_map([], |r| r.get(0)).unwrap().map(Result::unwrap).collect();
    assert_eq!(bodies, [SECRET, "after the checkpoint"]);
    let chroma = rusqlite::Connection::open(root.join("open-webui/vector_db/chroma.sqlite3")).unwrap();
    assert_eq!(chroma.query_row("SELECT id FROM embeddings", [], |r| r.get::<_, String>(0)).unwrap(), "e1");
    assert_eq!(std::fs::read(root.join("open-webui/vector_db/0f3a/data_level0.bin")).unwrap(), vec![7u8; 5000]);
    assert_eq!(std::fs::read_to_string(root.join("open-webui/uploads/notes.txt")).unwrap(), "uploaded");
    assert_eq!(std::fs::read_to_string(root.join("Projects/p1/src/main.py")).unwrap(), "print('ciao')\n");
    assert_eq!(std::fs::read_to_string(root.join(".env")).unwrap(), "WEBUI_SECRET_KEY=s\n");
    for absent in ["open-webui/cache", "open-webui/open-webui.pid", "open-webui/webui.db-wal", "engine.log", "Projects/p1/hosts"] {
        assert!(std::fs::symlink_metadata(root.join(absent)).is_err(), "{absent} is not copied");
    }
    let manifest: Value = serde_json::from_slice(&std::fs::read(root.join("manifest.json")).unwrap()).unwrap();
    assert_eq!(manifest["skipped"], json!(["Projects/p1/hosts"]));
    drop(writer);
}

#[test]
fn a_damaged_archive_or_another_key_is_refused() {
    let temp = Temp::new();
    let (support, _writer) = support(&temp.0);
    let archive = backup(&support, "20261030-101501").unwrap();
    let mut bytes = std::fs::read(&archive).unwrap();
    let middle = bytes.len() / 2;
    bytes[middle] ^= 0x40;
    let damaged = temp.0.join("damaged.earendel-backup");
    std::fs::write(&damaged, &bytes).unwrap();
    assert!(verify(&damaged, &support).is_err());
    std::fs::write(support.join("backup.key"), format!("{}\n", "ab".repeat(32))).unwrap();
    assert!(verify(&archive, &support).is_err());
    let restored = temp.0.join("restored");
    assert!(extract(&archive, &support, &restored).is_err());
    assert!(std::fs::read_dir(support.join("backups")).unwrap().flatten().all(|e| !e.file_name().to_string_lossy().starts_with(".work")));
}

#[test]
fn only_one_backup_runs_and_old_archives_are_pruned() {
    let temp = Temp::new();
    let (support, _writer) = support(&temp.0);
    std::fs::create_dir_all(support.join("backup.lock")).unwrap();
    std::fs::write(support.join("backup.lock/pid"), format!("{}\n", std::process::id())).unwrap();
    assert_eq!(backup(&support, "20261030-000000").unwrap_err(), "Una copia è già in corso.");
    // A lock whose process is gone is taken over.
    std::fs::write(support.join("backup.lock/pid"), "999999\n").unwrap();
    for n in 0..(KEEP + 2) {
        backup(&support, &format!("20261030-0000{n:02}")).unwrap();
    }
    let kept = archives(&support.join("backups"));
    assert_eq!(kept.len(), KEEP);
    assert!(kept[0].ends_with(format!("earendel-20261030-000002.{EXTENSION}")));
}

#[test]
fn extraction_never_writes_into_a_folder_with_files() {
    let temp = Temp::new();
    let (support, _writer) = support(&temp.0);
    let archive = backup(&support, "20261030-101502").unwrap();
    let busy = temp.0.join("busy");
    std::fs::create_dir_all(&busy).unwrap();
    std::fs::write(busy.join("mine.txt"), "keep").unwrap();
    assert!(extract(&archive, &support, &busy).is_err());
    assert_eq!(std::fs::read_to_string(busy.join("mine.txt")).unwrap(), "keep");
}

#[test]
fn the_backup_keeps_what_arc_remembers_and_the_person_chose() {
    let temp = Temp::new();
    let (support, _writer) = support(&temp.0);
    let kept = [
        ("memory/chat-1.json", "{\"facts\": [\"likes Rust\"]}"),
        ("learned/lesson-1.json", "{\"lesson\": \"run the tests\"}"),
        ("connectors.json", "{\"on\": [\"files\"]}"),
        ("cloud.json", "{\"enabled\": false}"),
        ("cloud-chats/chat-1.json", "{\"model\": \"local\"}"),
        ("arc-settings.json", "{\"terminal\": \"protected\"}"),
        ("prewarm-settings.json", "{}"),
        ("language", "en\n"),
    ];
    // Made again on this Mac, bound to it, or the backup's own files: never in the archive.
    let left_out = [
        ("web-search-key", "k"),
        ("connectors-key", "k"),
        ("engine-admin-key", "k"),
        ("engine-cloud-key", "k"),
        ("chatgpt.json", "{}"),
        ("external-clients.json", "{}"),
        ("connectors-chat.json", "{}"),
        ("cloud-usage.json", "{}"),
        ("models/big.gguf", "weights"),
    ];
    for (path, body) in kept.iter().chain(left_out.iter()) {
        let file = support.join(path);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, body).unwrap();
    }
    let archive = backup(&support, "20261129-120000").unwrap();
    let dest = temp.0.join("restored");
    extract(&archive, &support, &dest).unwrap();
    let root = dest.join("earendel");
    for (path, body) in kept {
        assert_eq!(std::fs::read_to_string(root.join(path)).unwrap_or_default(), body, "{path} is in the backup");
    }
    for (path, _) in left_out.iter().chain([("backup.key", "")].iter()) {
        assert!(std::fs::symlink_metadata(root.join(path)).is_err(), "{path} is not in the backup");
    }
}

/// The names the host's code writes directly in the support folder: `support….join("name")` and
/// the `FILE`/`DIR` constants of the modules that keep a store there (not `.earendel/…`, which is
/// inside a project). Test modules are left out.
fn support_names_in_the_code() -> std::collections::BTreeSet<String> {
    fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
        for entry in std::fs::read_dir(dir).unwrap().flatten() {
            let path = entry.path();
            let name = entry.file_name().to_string_lossy().into_owned();
            if path.is_dir() {
                if name != "tests" && name != "target" {
                    walk(&path, out);
                }
            } else if name.ends_with(".rs") && name != "tests.rs" && !name.ends_with("_tests.rs") {
                out.push(path);
            }
        }
    }
    let mut files = Vec::new();
    walk(&Path::new(env!("CARGO_MANIFEST_DIR")).join(".."), &mut files);
    let mut names = std::collections::BTreeSet::new();
    let literal = |rest: &str| rest.split('"').next().map(|s| s.split('/').next().unwrap_or("").to_string());
    for file in files {
        let text = std::fs::read_to_string(&file).unwrap();
        let code = match text.find("#[cfg(test)]\nmod tests {") {
            Some(at) => &text[..at],
            None => &text[..],
        };
        for (at, _) in code.match_indices(".join(\"") {
            let before = code[..at].trim_end();
            if before.ends_with("support") || before.ends_with("support_dir()") || before.ends_with("support()") || before.ends_with("support_dir()?") || before.ends_with("support_from_env()") {
                names.extend(literal(&code[at + ".join(\"".len()..]));
            }
        }
        names.extend(spelled_out(code));
        for line in code.lines() {
            for prefix in ["pub const FILE: &str = \"", "pub const DIR: &str = \"", "pub const FILE_NAME: &str = \"", "pub const CHOICES_DIR: &str = \"", "pub const ADMIN_FILE: &str = \"", "pub const CLOUD_PASS_FILE: &str = \""] {
                if let Some(rest) = line.trim_start().strip_prefix(prefix) {
                    names.extend(literal(rest).filter(|n| !n.starts_with('.')));
                }
            }
        }
    }
    names
}

/// Names written out as `…Application Support/Earendel/<name>` (the crates that build the path from
/// the home folder, the Swift app, the scripts).
fn spelled_out(code: &str) -> Vec<String> {
    const AT: &str = "Application Support/Earendel/";
    code.match_indices(AT)
        .map(|(at, _)| code[at + AT.len()..].chars().take_while(|c| c.is_ascii_alphanumeric() || "._-".contains(*c)).collect::<String>())
        .map(|n| n.trim_end_matches('.').to_string())
        .filter(|n| !n.is_empty())
        .collect()
}

/// The support folder's names in the Swift app (not its `*Check.swift` tests) and in mac-setup.sh:
/// spelled out, `support.appendingPathComponent("…")`, `${SUPPORT}/…`, `${support}/…`, `${ROOT}/…`.
fn support_names_in_the_app_and_setup() -> std::collections::BTreeSet<String> {
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
    let mut texts = Vec::new();
    for entry in std::fs::read_dir(repo.join("packaging")).unwrap().flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.ends_with(".swift") && !name.ends_with("Check.swift") {
            texts.push(std::fs::read_to_string(entry.path()).unwrap());
        }
    }
    let setup = std::fs::read_to_string(repo.join("scripts/mac-setup.sh")).unwrap();
    let mut names: std::collections::BTreeSet<String> = texts.iter().chain([&setup]).flat_map(|t| spelled_out(t)).collect();
    let take = |rest: &str| rest.chars().take_while(|c| c.is_ascii_alphanumeric() || "._-".contains(*c)).collect::<String>();
    for text in &texts {
        for (at, _) in text.match_indices("support.appendingPathComponent(\"") {
            names.insert(take(&text[at + "support.appendingPathComponent(\"".len()..]));
        }
    }
    for prefix in ["${SUPPORT}/", "${support}/", "${ROOT}/"] {
        for (at, _) in setup.match_indices(prefix) {
            names.insert(take(&setup[at + prefix.len()..]));
        }
    }
    names.retain(|n| !n.is_empty());
    names
}

#[test]
fn every_store_in_the_support_folder_is_copied_or_left_out_on_purpose() {
    let mut names = support_names_in_the_code();
    let app = support_names_in_the_app_and_setup();
    for known in ["chat-mode", "primo-accesso.txt", "voice.log", "task-loop.pid"] {
        assert!(app.contains(known), "the app and setup scan finds {known}: {app:?}");
    }
    assert!(names.contains("SkillUsage") && names.contains("RuntimeDiagnostics"), "spelled-out paths are found: {names:?}");
    names.extend(app);
    // The scan finds what it must: a store kept by a constant and one joined in place.
    for known in ["memory", "learned", "arc-settings.json", "open-webui", "prewarm-settings.json", "backup.key"] {
        assert!(names.contains(known), "the scan finds {known}: {names:?}");
    }
    let undecided: Vec<&String> = names.iter().filter(|n| !ENTRIES.contains(&n.as_str()) && !NOT_COPIED.iter().any(|(m, _, _)| m == n)).collect();
    assert!(undecided.is_empty(), "add these to ENTRIES or to NOT_COPIED with the reason: {undecided:?}");
    for (name, _, _) in NOT_COPIED {
        assert!(!ENTRIES.contains(&name), "{name} is both copied and left out");
    }
}

#[test]
fn a_file_that_goes_away_during_the_copy_is_skipped_not_fatal() {
    let temp = Temp::new();
    let target = temp.0.join("stage");
    std::fs::create_dir_all(&target).unwrap();
    let mut staged = Staged { files: Vec::new(), skipped: Vec::new() };
    stage(&temp.0.join("gone.txt"), &target.join("gone.txt"), "Projects/p1/gone.txt", &mut staged).unwrap();
    assert_eq!(staged.skipped, ["Projects/p1/gone.txt"]);
    assert!(staged.files.is_empty());
}

#[test]
fn a_staging_folder_left_by_a_killed_backup_is_removed_later() {
    let temp = Temp::new();
    let (support, _writer) = support(&temp.0);
    let backups = support.join("backups");
    std::fs::create_dir_all(backups.join(".work-old/earendel")).unwrap();
    std::fs::write(backups.join(".work-old/earendel/.env"), "plaintext").unwrap();
    std::fs::create_dir_all(backups.join(".work-recent")).unwrap();
    let day_ago = std::time::SystemTime::now() - std::time::Duration::from_secs(2 * 86_400);
    std::fs::File::open(backups.join(".work-old")).unwrap().set_modified(day_ago).unwrap();
    backup(&support, "20261129-120001").unwrap();
    assert!(!backups.join(".work-old").exists(), "an old staging folder holds plaintext: removed");
    assert!(backups.join(".work-recent").exists(), "a recent one may belong to a running verify: kept");
}

fn rows(db: &Path) -> Vec<String> {
    let copy = rusqlite::Connection::open(db).unwrap();
    let mut statement = copy.prepare("SELECT body FROM chat ORDER BY id").unwrap();
    let found: Vec<String> = statement.query_map([], |r| r.get(0)).unwrap().map(Result::unwrap).collect();
    found
}

/// A restore on the same Mac, end to end: the archive made from the app brings back the chat, the
/// projects and the settings; what was there goes aside (never deleted), the services are stopped
/// only once the archive has been opened and checked, and the key stays.
#[test]
fn a_restore_on_the_same_mac_brings_everything_back_and_keeps_what_was_there() {
    let temp = Temp::new();
    let (support, writer) = support(&temp.0);
    std::fs::create_dir_all(support.join("memory")).unwrap();
    std::fs::write(support.join("memory/chat-1.json"), "{\"facts\": [\"likes Rust\"]}").unwrap();
    std::fs::write(support.join("models.keep"), "not a store").unwrap();
    let archive = backup(&support, "20261129-130000").unwrap();
    let key = std::fs::read_to_string(support.join("backup.key")).unwrap();
    // Life goes on after the copy: a new chat row, a project file removed, a new setting.
    writer.execute("INSERT INTO chat (body) VALUES ('written after the copy')", []).unwrap();
    drop(writer);
    std::fs::remove_file(support.join("Projects/p1/src/main.py")).unwrap();
    std::fs::write(support.join("language"), "it\n").unwrap();
    let stopped = std::cell::Cell::new(false);
    let restored = restore(&archive, &support, None, "20261129-140000", || {
        stopped.set(true);
        Ok(())
    })
    .unwrap();
    assert!(stopped.get(), "the services were stopped before the swap");
    assert_eq!(restored.files, 7);
    assert!(!restored.key_installed);
    assert_eq!(rows(&support.join("open-webui/webui.db")), [SECRET]);
    assert_eq!(std::fs::read_to_string(support.join("Projects/p1/src/main.py")).unwrap(), "print('ciao')\n");
    assert_eq!(std::fs::read_to_string(support.join("memory/chat-1.json")).unwrap(), "{\"facts\": [\"likes Rust\"]}");
    assert!(!support.join("language").exists(), "a store the copy did not have is set aside too");
    assert_eq!(std::fs::read_to_string(support.join("backup.key")).unwrap(), key, "the key is unchanged");
    assert_eq!(std::fs::read_to_string(support.join("models.keep")).unwrap(), "not a store", "what the copy does not hold is not touched");
    assert_eq!(std::fs::read_to_string(support.join("engine.log")).unwrap(), "not part of the copy");
    // What was there before the restore is aside, whole, under backups.
    let aside = &restored.aside;
    assert!(aside.starts_with(support.join("backups")), "{aside:?}");
    assert_eq!(std::fs::metadata(aside).unwrap().permissions().mode() & 0o777, 0o700);
    assert_eq!(rows(&aside.join("open-webui/webui.db")), [SECRET, "written after the copy"]);
    assert_eq!(std::fs::read_to_string(aside.join("language")).unwrap(), "it\n");
    assert!(!aside.join("Projects/p1/src/main.py").exists());
    // No plaintext staging left, no lock, and the next backup still works and ignores the aside folder.
    assert!(std::fs::read_dir(support.join("backups")).unwrap().flatten().all(|e| !e.file_name().to_string_lossy().starts_with(".work")));
    assert!(!support.join("backup.lock").exists());
    let again = backup(&support, "20261129-150000").unwrap();
    assert_eq!(verify(&again, &support).unwrap(), 7);
}

/// A restore on another Mac: its own backup.key is not the one that made the copy (or it has none).
/// It asks for the key file, touches nothing and creates no key; with the key file it restores, and
/// a Mac with no key of its own keeps that key for its next copies.
#[test]
fn a_restore_on_another_mac_asks_for_the_key_and_works_with_it() {
    let first = Temp::new();
    let (support_a, _writer) = support(&first.0);
    let archive = backup(&support_a, "20261129-130001").unwrap();
    let other = Temp::new();
    let support_b = other.0.join("Earendel");
    std::fs::create_dir_all(support_b.join("Projects/mine")).unwrap();
    std::fs::write(support_b.join("Projects/mine/notes.md"), "B's own").unwrap();
    let stopped = std::cell::Cell::new(false);
    let refused = restore(&archive, &support_b, None, "20261129-140001", || {
        stopped.set(true);
        Ok(())
    })
    .unwrap_err();
    assert!(matches!(refused, RestoreError::NeedsKey(_)), "{refused:?}");
    assert!(refused.message().contains("backup.key"), "it says which file it needs: {}", refused.message());
    assert!(!stopped.get(), "nothing is stopped for an archive that does not open");
    assert!(!support_b.join("backup.key").exists(), "no key is made by a restore");
    assert_eq!(std::fs::read_to_string(support_b.join("Projects/mine/notes.md")).unwrap(), "B's own");
    // The key brought from the first Mac (a copy of its backup.key, anywhere on this Mac).
    let carried = other.0.join("carried-backup.key");
    std::fs::copy(support_a.join("backup.key"), &carried).unwrap();
    let restored = restore(&archive, &support_b, Some(&carried), "20261129-140002", || Ok(())).unwrap();
    assert!(restored.key_installed);
    assert_eq!(std::fs::read(support_b.join("backup.key")).unwrap(), std::fs::read(support_a.join("backup.key")).unwrap());
    assert_eq!(std::fs::metadata(support_b.join("backup.key")).unwrap().permissions().mode() & 0o777, 0o600);
    assert_eq!(rows(&support_b.join("open-webui/webui.db")), [SECRET]);
    assert_eq!(std::fs::read_to_string(support_b.join("Projects/p1/src/main.py")).unwrap(), "print('ciao')\n");
    assert_eq!(std::fs::read_to_string(restored.aside.join("Projects/mine/notes.md")).unwrap(), "B's own");

    // A third Mac with a key of its own: the carried key opens the copy, its own key stays.
    let third = Temp::new();
    let support_c = third.0.join("Earendel");
    std::fs::create_dir_all(&support_c).unwrap();
    std::fs::write(support_c.join("backup.key"), format!("{}\n", "cd".repeat(32))).unwrap();
    assert!(matches!(restore(&archive, &support_c, None, "20261129-140003", || Ok(())).unwrap_err(), RestoreError::NeedsKey(_)));
    let restored = restore(&archive, &support_c, Some(&carried), "20261129-140004", || Ok(())).unwrap();
    assert!(!restored.key_installed);
    assert_eq!(std::fs::read_to_string(support_c.join("backup.key")).unwrap(), format!("{}\n", "cd".repeat(32)));
    assert_eq!(rows(&support_c.join("open-webui/webui.db")), [SECRET]);
}

/// A damaged archive, a key file that does not open it, or services that will not stop: nothing in
/// the support folder changes, and the person reads what happened.
#[test]
fn a_restore_that_cannot_finish_changes_nothing() {
    let temp = Temp::new();
    let (support, writer) = support(&temp.0);
    let archive = backup(&support, "20261129-130002").unwrap();
    writer.execute("INSERT INTO chat (body) VALUES ('kept')", []).unwrap();
    drop(writer);
    let mut bytes = std::fs::read(&archive).unwrap();
    let middle = bytes.len() / 2;
    bytes[middle] ^= 0x40;
    let damaged = temp.0.join("damaged.earendel-backup");
    std::fs::write(&damaged, &bytes).unwrap();
    let error = restore(&damaged, &support, None, "20261129-140005", || panic!("not stopped")).unwrap_err();
    assert!(matches!(error, RestoreError::NeedsKey(_)), "a damaged archive reads as another key's: {error:?}");
    let wrong = temp.0.join("wrong.key");
    std::fs::write(&wrong, "ef".repeat(32)).unwrap();
    let error = restore(&archive, &support, Some(&wrong), "20261129-140006", || panic!("not stopped")).unwrap_err();
    assert!(matches!(error, RestoreError::NeedsKey(_)), "{error:?}");
    let not_ours = temp.0.join("notes.txt");
    std::fs::write(&not_ours, "hello").unwrap();
    let error = restore(&not_ours, &support, None, "20261129-140007", || panic!("not stopped")).unwrap_err();
    assert_eq!(error, RestoreError::Failed("Questo file non è una copia di Earendel: scegli un file .earendel-backup.".into()));
    let error = restore(&archive, &support, None, "20261129-140008", || Err(RestoreError::Failed("port 47321 is held by another program".into()))).unwrap_err();
    assert!(error.message().contains("47321"), "{error:?}");
    assert_eq!(rows(&support.join("open-webui/webui.db")), [SECRET, "kept"]);
    assert!(!support.join("backups/before-restore-20261129-140008").exists());
    assert!(!support.join("backup.lock").exists());
}

/// A SQLite file a running job removes between the listing and `VACUUM INTO` is skipped like any
/// other file that went away, not a failed backup.
#[test]
fn a_database_that_goes_away_before_its_snapshot_is_skipped() {
    let temp = Temp::new();
    assert_eq!(snapshot_or_gone(&temp.0.join("gone.db"), &temp.0.join("copy.db")), Ok(false));
    assert!(!temp.0.join("copy.db").exists());
    let db = rusqlite::Connection::open(temp.0.join("here.db")).unwrap();
    db.execute_batch("CREATE TABLE t (x); INSERT INTO t VALUES (1);").unwrap();
    assert_eq!(snapshot_or_gone(&temp.0.join("here.db"), &temp.0.join("here-copy.db")), Ok(true));
    assert!(temp.0.join("here-copy.db").exists());
}

/// What the copy dialog names as left out covers every kind in NOT_COPIED.
#[test]
fn every_kind_left_out_is_named_for_the_dialog() {
    for (name, kind, why) in NOT_COPIED {
        assert!(!why.is_empty(), "{name}");
        assert!(left_out_lines().iter().any(|(k, _)| *k == kind), "{kind:?} ({name}) has no line");
    }
}

/// An archive as the app wrote it before its manifest listed the names it copies (8 names, no
/// `entries`), sealed with this Mac's key.
fn old_archive(support: &Path, temp: &Path) -> PathBuf {
    let tree = temp.join("old-tree/earendel");
    std::fs::create_dir_all(tree.join("open-webui")).unwrap();
    std::fs::create_dir_all(tree.join("Projects/old")).unwrap();
    std::fs::write(tree.join("Projects/old/a.txt"), "old project").unwrap();
    let db = rusqlite::Connection::open(tree.join("open-webui/webui.db")).unwrap();
    db.execute_batch("CREATE TABLE chat (id INTEGER PRIMARY KEY, body TEXT); INSERT INTO chat (body) VALUES ('old chat');").unwrap();
    drop(db);
    std::fs::write(tree.join(".env"), "WEBUI_SECRET_KEY=old\n").unwrap();
    let mut files = Vec::new();
    for rel in ["open-webui/webui.db", "Projects/old/a.txt", ".env"] {
        let path = tree.join(rel);
        files.push(json!({"path": rel, "bytes": std::fs::metadata(&path).unwrap().len(), "sha256": sha256_file(&path).unwrap()}));
    }
    std::fs::write(tree.join("manifest.json"), serde_json::to_vec(&json!({"format": "earendel-native-backup", "version": 1, "created": "20261101-000000", "files": files, "skipped": []})).unwrap()).unwrap();
    let tar = std::process::Command::new("/usr/bin/tar").args(["-c", "-f", "-", "-C"]).arg(temp.join("old-tree")).arg("earendel").output().unwrap();
    assert!(tar.status.success());
    let archive = temp.join("earendel-20261101-000000.earendel-backup");
    let ikm = key(support).unwrap();
    encrypt(&ikm, tar.stdout.as_slice(), std::fs::File::create(&archive).unwrap()).unwrap();
    archive
}

/// Restoring an archive made before today: only the names it holds come back; the memory, the
/// lessons and the settings it never copied stay as they are on this Mac.
#[test]
fn an_archive_made_before_its_names_were_listed_restores_only_what_it_holds() {
    let temp = Temp::new();
    let (support, writer) = support(&temp.0);
    drop(writer);
    for (path, body) in [("memory/chat-1.json", "remembered"), ("connectors.json", "{\"on\": []}"), ("language", "en\n")] {
        let file = support.join(path);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, body).unwrap();
    }
    let archive = old_archive(&support, &temp.0);
    let restored = restore(&archive, &support, None, "20261129-160000", || Ok(())).unwrap();
    assert_eq!(restored.files, 3);
    assert_eq!(rows(&support.join("open-webui/webui.db")), ["old chat"]);
    assert_eq!(std::fs::read_to_string(support.join("Projects/old/a.txt")).unwrap(), "old project");
    assert_eq!(std::fs::read_to_string(support.join("memory/chat-1.json")).unwrap(), "remembered");
    assert_eq!(std::fs::read_to_string(support.join("connectors.json")).unwrap(), "{\"on\": []}");
    assert_eq!(std::fs::read_to_string(support.join("language")).unwrap(), "en\n");
    assert!(!restored.aside.join("memory").exists(), "what the archive never copied is not set aside");
    assert_eq!(rows(&restored.aside.join("open-webui/webui.db")), [SECRET]);
}

/// The chat's re-creatable folders (its embedding and speech models, never in an archive) stay
/// with the chat on this Mac, so a restore needs no download.
#[test]
fn a_restore_keeps_the_chats_own_model_cache() {
    let temp = Temp::new();
    let (support, writer) = support(&temp.0);
    drop(writer);
    let archive = backup(&support, "20261129-160001").unwrap();
    let restored = restore(&archive, &support, None, "20261129-160002", || Ok(())).unwrap();
    assert_eq!(std::fs::read_to_string(support.join("open-webui/cache/embedding/models/huge.bin")).unwrap(), "re-creatable");
    assert!(!restored.aside.join("open-webui/cache").exists());
}

/// A move that fails halfway through the swap puts back every move made: the support folder is
/// as it was, and nothing of the copy is left in it.
#[test]
fn a_swap_that_fails_halfway_puts_everything_back() {
    let temp = Temp::new();
    let support = temp.0.join("Earendel");
    let (aside, root) = (temp.0.join("aside"), temp.0.join("root"));
    for dir in [&support, &aside, &root] {
        std::fs::create_dir_all(dir).unwrap();
    }
    for name in ["Projects", "memory", "learned"] {
        std::fs::create_dir_all(support.join(name)).unwrap();
        std::fs::write(support.join(name).join("live.txt"), format!("live {name}")).unwrap();
        std::fs::create_dir_all(root.join(name)).unwrap();
        std::fs::write(root.join(name).join("copy.txt"), format!("copy {name}")).unwrap();
    }
    let calls = std::cell::Cell::new(0);
    let error = swap(&support, &aside, &root, &["Projects", "memory", "learned"], |from, to| {
        calls.set(calls.get() + 1);
        if calls.get() == 4 {
            return Err(std::io::Error::other("disk said no"));
        }
        std::fs::rename(from, to)
    })
    .unwrap_err();
    assert!(error.contains("disk said no"), "{error}");
    for name in ["Projects", "memory", "learned"] {
        assert_eq!(std::fs::read_to_string(support.join(name).join("live.txt")).unwrap(), format!("live {name}"));
        assert!(!support.join(name).join("copy.txt").exists());
        assert_eq!(std::fs::read_to_string(root.join(name).join("copy.txt")).unwrap(), format!("copy {name}"));
    }
    assert_eq!(std::fs::read_dir(&aside).unwrap().count(), 0);
}

/// Review 2026-11-29: a restore wrote the carried key into `backup.key` after the swap, so a write
/// that failed reported "nothing was changed" over data already swapped, and left an empty
/// `backup.key`. The key is now written whole before the swap: a key that cannot be written stops
/// the restore with nothing changed and no key file.
#[test]
fn a_key_that_cannot_be_written_stops_the_restore_before_anything_changes() {
    let first = Temp::new();
    let (support_a, _writer) = support(&first.0);
    let archive = backup(&support_a, "20261129-170001").unwrap();
    let other = Temp::new();
    let support_b = other.0.join("Earendel");
    std::fs::create_dir_all(support_b.join("Projects/mine")).unwrap();
    std::fs::write(support_b.join("Projects/mine/notes.md"), "B's own").unwrap();
    let carried = other.0.join("carried-backup.key");
    std::fs::copy(support_a.join("backup.key"), &carried).unwrap();
    // The key's temporary file cannot be made (a folder holds its name).
    std::fs::create_dir_all(support_b.join("backup.key.new/held")).unwrap();
    let error = restore(&archive, &support_b, Some(&carried), "20261129-170002", || Ok(())).unwrap_err();
    assert!(matches!(error, RestoreError::FailedAfterStop(_)), "the services are brought back: {error:?}");
    assert!(error.message().contains("backup.key"), "{error:?}");
    assert!(!support_b.join("backup.key").exists(), "no key, empty or whole");
    assert_eq!(std::fs::read_to_string(support_b.join("Projects/mine/notes.md")).unwrap(), "B's own");
    assert!(!support_b.join("open-webui").exists(), "nothing of the copy came in");
    assert!(!support_b.join("backups/before-restore-20261129-170002").exists());
}

/// A swap that fails after the carried key was installed takes the key away again: the Mac is as
/// it was, with no key of another Mac left behind.
#[test]
fn a_swap_that_fails_after_the_key_was_installed_takes_the_key_back() {
    let first = Temp::new();
    let (support_a, _writer) = support(&first.0);
    let archive = backup(&support_a, "20261129-170003").unwrap();
    let other = Temp::new();
    let support_b = other.0.join("Earendel");
    std::fs::create_dir_all(support_b.join("Projects/mine")).unwrap();
    std::fs::write(support_b.join("Projects/mine/notes.md"), "B's own").unwrap();
    let carried = other.0.join("carried-backup.key");
    std::fs::copy(support_a.join("backup.key"), &carried).unwrap();
    let calls = std::cell::Cell::new(0);
    let error = restore_with(&archive, &support_b, Some(&carried), "20261129-170004", || Ok(()), |from, to| {
        calls.set(calls.get() + 1);
        if calls.get() == 3 {
            return Err(std::io::Error::other("disk said no"));
        }
        std::fs::rename(from, to)
    })
    .unwrap_err();
    assert!(matches!(error, RestoreError::FailedAfterStop(_)) && error.message().contains("disk said no"), "{error:?}");
    assert!(!support_b.join("backup.key").exists(), "the carried key is taken back");
    assert_eq!(std::fs::read_to_string(support_b.join("Projects/mine/notes.md")).unwrap(), "B's own");
    assert!(!support_b.join("open-webui").exists());
}

/// A `backup.key` left empty by a write cut short never made a copy: the next backup makes a real
/// key in its place instead of failing with "the key is too short" for ever, and a restore with a
/// carried key installs it there.
#[test]
fn an_empty_key_file_left_by_a_cut_write_is_replaced() {
    let temp = Temp::new();
    let (support, _writer) = support(&temp.0);
    std::fs::write(support.join("backup.key"), "").unwrap();
    let archive = backup(&support, "20261129-170005").unwrap();
    let key = std::fs::read_to_string(support.join("backup.key")).unwrap();
    assert_eq!(key.trim().len(), 64, "{key:?}");
    assert_eq!(std::fs::metadata(support.join("backup.key")).unwrap().permissions().mode() & 0o777, 0o600);
    assert!(!support.join("backup.key.new").exists());
    let other = Temp::new();
    let support_b = other.0.join("Earendel");
    std::fs::create_dir_all(&support_b).unwrap();
    std::fs::write(support_b.join("backup.key"), "\n").unwrap();
    let carried = other.0.join("carried-backup.key");
    std::fs::copy(support.join("backup.key"), &carried).unwrap();
    let restored = restore(&archive, &support_b, Some(&carried), "20261129-170006", || Ok(())).unwrap();
    assert!(restored.key_installed);
    assert_eq!(std::fs::read_to_string(support_b.join("backup.key")).unwrap(), key);
    assert_eq!(rows(&support_b.join("open-webui/webui.db")), [SECRET]);
}

/// The encrypted copy must keep ordinary files whose names look like SQLite sidecars or pid files.
#[test]
fn an_older_snapshot_restores_the_whole_project_over_newer_data() {
    let temp = Temp::new();
    let home = temp.0.join("Casa di Zoë");
    let support = home.join("Library/Application Support/Earendel");
    let files = [
        ("Projects/Città del sole/turno-journal", "caffè"),
        ("Projects/Città del sole/scena.pid", "lighting design"),
        ("Projects/Città del sole/audio-wal", "original"),
        ("Projects/Città del sole/nota-shm", "written note"),
        ("memory/preferenze.json", r#"{"language":"it"}"#),
        ("developer-settings.json", r#"{"permission":"ask"}"#),
        ("model-engine.json", r#"{"roles":{"heavy":"chosen-model"}}"#),
    ];
    for (name, contents) in files {
        let path = support.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, contents).unwrap();
    }
    let db_path = support.join("open-webui/webui.db");
    std::fs::create_dir_all(db_path.parent().unwrap()).unwrap();
    let writer = rusqlite::Connection::open(&db_path).unwrap();
    writer.execute_batch("PRAGMA journal_mode=WAL; PRAGMA user_version=3; CREATE TABLE chat(body TEXT); INSERT INTO chat VALUES ('prima')").unwrap();
    // The engine's downloaded registry manifest lives beside the weights, outside copied settings.
    let model_manifest = support.join("models/manifests/chosen-model/latest");
    std::fs::create_dir_all(model_manifest.parent().unwrap()).unwrap();
    std::fs::write(&model_manifest, r#"{"schemaVersion":2,"layers":[]}"#).unwrap();
    let archive = backup(&support, "20261130-080000").unwrap();
    let new_manifest = r#"{"schemaVersion":2,"layers":[],"annotations":{"revision":"new"}}"#;
    std::fs::write(&model_manifest, new_manifest).unwrap();
    writer.execute_batch("PRAGMA user_version=4; ALTER TABLE chat ADD COLUMN title TEXT; UPDATE chat SET title='dopo'").unwrap();
    for (name, _) in files {
        std::fs::remove_file(support.join(name)).unwrap();
    }
    let cut = support.join("backups/.earendel-cut.earendel-backup.partial");
    let bytes = std::fs::read(&archive).unwrap();
    std::fs::write(&cut, &bytes[..bytes.len() / 2]).unwrap();
    assert_eq!(archives(&support.join("backups")), [archive.clone()]);
    assert!(restore(&cut, &support, None, "cut", || panic!("must not stop the writer")).is_err());
    let result = restore(&archive, &support, None, "20261130-080001", || {
        assert_eq!(writer.query_row("SELECT title FROM chat", [], |r| r.get::<_, String>(0)).unwrap(), "dopo");
        drop(writer);
        Ok(())
    }).unwrap();
    for (name, contents) in files {
        assert_eq!(std::fs::read_to_string(support.join(name)).unwrap_or_default(), contents, "{name}");
    }
    let restored = rusqlite::Connection::open(&db_path).unwrap();
    assert_eq!(restored.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0)).unwrap(), 3);
    assert_eq!(restored.query_row("SELECT body FROM chat", [], |r| r.get::<_, String>(0)).unwrap(), "prima");
    let newer = rusqlite::Connection::open(result.aside.join("open-webui/webui.db")).unwrap();
    assert_eq!(newer.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0)).unwrap(), 4);
    assert_eq!(newer.query_row("SELECT title FROM chat", [], |r| r.get::<_, String>(0)).unwrap(), "dopo");
    assert_eq!(result.files, files.len() + 1);
    assert_eq!(std::fs::read_to_string(model_manifest).unwrap(), new_manifest);
}

/// Exercise the real service-stop path on a private port. Only this child's socket is inspected.
#[test]
fn restoring_with_a_listening_chat_stops_the_writer_before_swapping_the_database() {
    use std::io::BufRead;
    let temp = Temp::new();
    let (support, writer) = support(&temp.0);
    assert_eq!(cli_in(&["native".into()], &support, || panic!("a backup stopped the chat")), 0);
    let archive = archives(&support.join("backups")).pop().unwrap();
    let restore_args = ["restore".into(), archive.to_str().unwrap().into()];
    drop(writer);
    let script = temp.0.join("open-webui/serve.py");
    std::fs::create_dir_all(script.parent().unwrap()).unwrap();
    std::fs::write(&script, r#"
import signal, socket, sqlite3, sys
db = sqlite3.connect(sys.argv[1])
db.execute("INSERT INTO chat(body) VALUES ('running chat')")
db.commit()
listener = socket.socket()
listener.bind(("127.0.0.1", 0))
listener.listen()
signal.alarm(120)
print(listener.getsockname()[1], flush=True)
signal.pause()
"#).unwrap();
    let mut chat = Command::new("/usr/bin/python3")
        .args(["-I", "-B"])
        .arg(script)
        .arg(support.join("open-webui/webui.db"))
        .env("HOME", &temp.0)
        .stdout(Stdio::piped())
        .spawn().unwrap();
    let mut port = String::new();
    std::io::BufReader::new(chat.stdout.take().unwrap()).read_line(&mut port).unwrap();
    let port = port.trim().parse::<u16>().unwrap();
    // A foreign process can have "open-webui" in an argument, here the path of its database.
    assert_eq!(cli_in(&restore_args, &support, || stop_services(&support, &[(port, "open-webui/open-webui.pid")])), 1);
    assert!(chat.try_wait().unwrap().is_none());
    assert_eq!(rows(&support.join("open-webui/webui.db")), [SECRET, "running chat"]);
    std::fs::write(support.join("open-webui/open-webui.pid"), chat.id().to_string()).unwrap();
    assert_eq!(cli_in(&restore_args, &support, || stop_services(&support, &[(port, "open-webui/open-webui.pid")])), 0);
    let aside = std::fs::read_dir(support.join("backups")).unwrap().map(Result::unwrap)
        .find(|entry| entry.file_name().to_string_lossy().starts_with("before-restore-")).unwrap().path();
    use std::os::unix::process::ExitStatusExt;
    assert_eq!(chat.wait().unwrap().signal(), Some(libc::SIGTERM));
    assert_eq!(rows(&support.join("open-webui/webui.db")), [SECRET]);
    assert_eq!(rows(&aside.join("open-webui/webui.db")), [SECRET, "running chat"]);
}

/// The 0.3.0 backup-common.sh (5209dc97) sealed a different tar with GnuPG. This fixture
/// uses that writer, a synthetic six-member payload and backup.key = "ab" repeated 32 times.
#[test]
fn a_legacy_docker_archive_never_replaces_native_data() {
    let temp = Temp::new();
    let (support, _writer) = support(&temp.0);
    let archive = temp.0.join("earendel-20261030T000000Z.tar.gpg");
    std::fs::write(&archive, include_bytes!("fixtures/0.3.0.tar.gpg")).unwrap();
    for key in [None, Some("ab".repeat(32))] {
        if let Some(key) = key {
            std::fs::write(support.join("backup.key"), key).unwrap();
        }
        let err = restore(&archive, &support, None, "legacy", || panic!("legacy archive stopped the chat")).unwrap_err();
        assert!(matches!(err, RestoreError::Failed(ref message) if message.contains("0.3.0") && message.contains("restore.sh --yes") && message.contains("backup.key")), "{err:?}");
    }
    let renamed = temp.0.join("renamed.earendel-backup");
    std::fs::rename(&archive, &renamed).unwrap();
    let err = restore(&renamed, &support, None, "legacy", || panic!("renamed legacy archive stopped the chat")).unwrap_err();
    assert!(matches!(err, RestoreError::Failed(ref message) if message.contains("restore.sh --yes")));
    assert_eq!(rows(&support.join("open-webui/webui.db")), [SECRET]);
    assert!(!support.join("backups/before-restore-legacy").exists());
}
