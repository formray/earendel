//! No-follow file operations on a real temporary directory: every refusal the Python tests check.
//! Each test names the Python test(s) whose refusal it re-implements.
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};

use earendel_sandbox::fsops::{FsError, Root};
use earendel_sandbox::{WorkspaceError, MAX_FILE_BYTES};

const UNSAFE: FsError = FsError::Workspace(WorkspaceError::UnsafePath);
const RESTRICTED: FsError = FsError::Workspace(WorkspaceError::RestrictedFile);

struct Temp(PathBuf);

impl Temp {
    fn new() -> Temp {
        let mut bytes = [0u8; 8];
        std::io::Read::read_exact(
            &mut std::fs::File::open("/dev/urandom").unwrap(),
            &mut bytes,
        )
        .unwrap();
        let name: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
        let path = std::env::temp_dir().join(format!("earendel-workspace-test-{name}"));
        std::fs::create_dir(&path).unwrap();
        Temp(path.canonicalize().unwrap())
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn setup() -> (Temp, Root, PathBuf) {
    let temp = Temp::new();
    let root = Root::create(&temp.0.join("project")).unwrap();
    let outside = temp.0.join("outside");
    std::fs::write(&outside, "unchanged").unwrap();
    (temp, root, outside)
}

fn entries(path: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(path)
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

/// tests/test_developer_workspace.py::FileSafety::test_paths_secrets_and_internal_names_fail_without_touching_outside
#[test]
fn paths_secrets_and_internal_names_fail_without_touching_outside() {
    let (_temp, root, outside) = setup();
    let absolute = outside.to_str().unwrap().to_owned();
    for path in [
        "../outside",
        absolute.as_str(),
        "a/../../outside",
        "a\\b",
        "a//b",
        "./a",
        ".env",
        "folder/.env.local",
        "id_rsa",
        "credentials",
        "credentials.json",
        "secrets.json",
        "cert.pem",
        "build/app",
        ".earendel/history/a",
        "node_modules/a",
        "target/a",
        "a:b",
    ] {
        let result = root.atomic(path, b"bad", false, 0o600);
        assert!(
            result == Err(UNSAFE) || result == Err(RESTRICTED),
            "{path}: {result:?}"
        );
    }
    assert_eq!(std::fs::read_to_string(&outside).unwrap(), "unchanged");
    assert!(
        entries(root.path()).is_empty(),
        "nothing created: {:?}",
        entries(root.path())
    );
}

/// tests/test_developer_workspace.py::FileSafety::test_symlink_directory_leaf_and_hardlink_are_rejected
/// (+ test_developer_check_identity.py::test_hardlink_binary_and_parent_symlink_ineligible_sources_keep_raw,
///  test_developer_data.py::test_import_rejects_leaf_and_parent_symlinks_hardlinks_and_all_sidecars: same refusals)
#[test]
fn symlink_directory_leaf_and_hardlink_are_rejected() {
    let (temp, root, outside) = setup();
    std::os::unix::fs::symlink(&outside, root.path().join("link")).unwrap();
    assert_eq!(root.read("link", false), Err(UNSAFE));
    assert_eq!(root.atomic("link", b"bad", false, 0o600), Err(UNSAFE));
    std::fs::remove_file(root.path().join("link")).unwrap();
    std::os::unix::fs::symlink(&temp.0, root.path().join("folder")).unwrap();
    assert_eq!(
        root.atomic("folder/outside", b"bad", false, 0o600),
        Err(UNSAFE)
    );
    assert_eq!(root.read("folder/outside", false), Err(UNSAFE));
    std::fs::remove_file(root.path().join("folder")).unwrap();
    std::fs::hard_link(&outside, root.path().join("linked")).unwrap();
    assert_eq!(root.read("linked", false), Err(UNSAFE));
    assert_eq!(root.atomic("linked", b"bad", false, 0o600), Err(UNSAFE));
    assert_eq!(std::fs::read_to_string(&outside).unwrap(), "unchanged");
    assert_eq!(std::fs::metadata(&outside).unwrap().nlink(), 2);
}

/// A symlink at every level of a deep path is refused, whatever it points to (inside or out).
#[test]
fn symlink_at_each_level_is_refused() {
    let (temp, root, _outside) = setup();
    root.atomic("a/b/c/file.txt", b"inside", false, 0o600)
        .unwrap();
    for (index, level) in ["a", "a/b", "a/b/c", "a/b/c/file.txt"].iter().enumerate() {
        let real = root.path().join(level);
        let saved = temp.0.join(format!("saved-{index}"));
        std::fs::rename(&real, &saved).unwrap();
        // The link points back at the genuine entry: even a link that stays inside is refused.
        std::os::unix::fs::symlink(&saved, &real).unwrap();
        assert_eq!(
            root.read("a/b/c/file.txt", false),
            Err(UNSAFE),
            "link at {level}"
        );
        assert_eq!(
            root.atomic("a/b/c/file.txt", b"bad", false, 0o600),
            Err(UNSAFE),
            "link at {level}"
        );
        std::fs::remove_file(&real).unwrap();
        std::fs::rename(&saved, &real).unwrap();
    }
    assert_eq!(root.read("a/b/c/file.txt", false).unwrap(), b"inside");
}

/// tests/test_developer_projects.py::test_directory_file_symlink_hardlink_and_fifo_rejected
/// (FIFO and directory where a file is expected; the FIFO open must not block).
#[test]
fn fifo_and_directory_instead_of_file_are_refused() {
    let (_temp, root, _outside) = setup();
    let fifo = root.path().join("pipe");
    let status = std::process::Command::new("/usr/bin/mkfifo")
        .arg(&fifo)
        .status()
        .unwrap();
    assert!(status.success());
    assert_eq!(root.read("pipe", false), Err(UNSAFE));
    assert_eq!(root.atomic("pipe", b"bad", false, 0o600), Err(UNSAFE));
    assert_eq!(
        root.read("pipe/x", false),
        Err(UNSAFE),
        "a FIFO is not a directory"
    );
    root.mkdir("folder").unwrap();
    assert_eq!(root.read("folder", false), Err(UNSAFE));
    assert_eq!(root.atomic("folder", b"bad", false, 0o600), Err(UNSAFE));
    root.atomic("file.txt", b"x", false, 0o600).unwrap();
    assert_eq!(
        root.read("file.txt/x", false),
        Err(UNSAFE),
        "a file is not a directory"
    );
    assert_eq!(root.atomic("file.txt/x", b"x", false, 0o600), Err(UNSAFE));
}

/// tests/test_developer_workspace.py::FileSafety::test_unicode_byte_limit_and_total_limit (the
/// per-file byte limit of `_bytes`: exactly `limit` passes, one more is file_too_large).
#[test]
fn size_limits() {
    let (_temp, root, _outside) = setup();
    let exact = "\u{e9}".repeat(MAX_FILE_BYTES / 2);
    root.atomic("utf8.txt", exact.as_bytes(), false, 0o600)
        .unwrap();
    assert_eq!(root.read("utf8.txt", false).unwrap(), exact.as_bytes());
    let over = "\u{e9}".repeat(MAX_FILE_BYTES / 2 + 1);
    root.atomic("utf8.txt", over.as_bytes(), false, 0o600)
        .unwrap();
    assert_eq!(
        root.read("utf8.txt", false),
        Err(FsError::Workspace(WorkspaceError::FileTooLarge))
    );
    assert_eq!(
        root.bytes("utf8.txt", false, over.len()).unwrap().len(),
        over.len()
    );
    assert_eq!(
        root.bytes("utf8.txt", false, 0),
        Err(FsError::Workspace(WorkspaceError::FileTooLarge))
    );
    root.atomic("empty.txt", b"", false, 0o600).unwrap();
    assert_eq!(root.bytes("empty.txt", false, 0).unwrap(), b"");
}

/// tests/test_developer_workspace.py::...::test_receipt_schema_paths_links_and_persistence_failure_are_closed
/// (link half: a symlinked or hard-linked internal receipt is refused by `_bytes(internal=True)`).
#[test]
fn internal_receipt_links_are_refused() {
    let (temp, root, _outside) = setup();
    root.mkdir(".earendel").unwrap();
    let receipt = root.path().join(".earendel/app-seals.json");
    let outside = temp.0.join("receipt");
    std::fs::write(&outside, "{}").unwrap();
    assert_eq!(
        root.read(".earendel/app-seals.json", true),
        Err(FsError::Workspace(WorkspaceError::FileNotFound))
    );
    std::os::unix::fs::symlink(&outside, &receipt).unwrap();
    assert_eq!(root.read(".earendel/app-seals.json", true), Err(UNSAFE));
    std::fs::remove_file(&receipt).unwrap();
    std::fs::hard_link(&outside, &receipt).unwrap();
    assert_eq!(root.read(".earendel/app-seals.json", true), Err(UNSAFE));
    std::fs::remove_file(&receipt).unwrap();
    std::fs::write(&receipt, "{}").unwrap();
    assert_eq!(root.read(".earendel/app-seals.json", true).unwrap(), b"{}");
    assert_eq!(
        root.read(".earendel/app-seals.json", false),
        Err(RESTRICTED),
        "internal paths need internal=true"
    );
}

/// Missing leaf: file_not_found; missing directory or dangling link: unsafe_path (as in Python,
/// where only the leaf's FileNotFoundError is translated).
#[test]
fn missing_file_directory_and_dangling_link() {
    let (temp, root, _outside) = setup();
    assert_eq!(
        root.read("missing.txt", false),
        Err(FsError::Workspace(WorkspaceError::FileNotFound))
    );
    assert_eq!(root.read("missing/x.txt", false), Err(UNSAFE));
    std::os::unix::fs::symlink(temp.0.join("nowhere"), root.path().join("dangling")).unwrap();
    assert_eq!(root.read("dangling", false), Err(UNSAFE));
    assert_eq!(root.atomic("dangling", b"x", false, 0o600), Err(UNSAFE));
    assert!(
        !temp.0.join("nowhere").exists(),
        "never created through the link"
    );
}

/// `_atomic`: creates missing directories 0700 and the file with the requested mode, replaces in
/// place keeping one link, and leaves no temporary behind.
#[test]
fn atomic_creates_replaces_and_cleans_up() {
    let (_temp, root, _outside) = setup();
    root.atomic("src/deep/main.rs", b"one", false, 0o600)
        .unwrap();
    root.atomic("src/deep/main.rs", b"two", false, 0o644)
        .unwrap();
    let file = root.path().join("src/deep/main.rs");
    assert_eq!(std::fs::read(&file).unwrap(), b"two");
    let meta = std::fs::symlink_metadata(&file).unwrap();
    assert!(meta.file_type().is_file() && meta.nlink() == 1);
    for directory in ["src", "src/deep"] {
        assert_eq!(
            std::fs::metadata(root.path().join(directory))
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o700
        );
    }
    assert_eq!(entries(&root.path().join("src/deep")), ["main.rs"]);
    let missing_root = Root::from_resolved(root.path().join("absent"));
    assert!(
        matches!(missing_root.read("a.txt", false), Err(FsError::Os(_))),
        "root open error is a raw OSError"
    );
}

/// `Workspace.__init__`: a symlinked root is refused.
#[test]
fn symlinked_root_is_refused() {
    let temp = Temp::new();
    std::fs::create_dir(temp.0.join("real")).unwrap();
    std::os::unix::fs::symlink(temp.0.join("real"), temp.0.join("alias")).unwrap();
    assert_eq!(
        Root::create(&temp.0.join("alias")).unwrap_err(),
        FsError::UnsafeRoot
    );
}

/// 0.5.0: the journal's undo copies are clones made through descriptors: never through a link
/// (the source's or a parent swapped for one), never of a multiply linked file, each private (0600).
#[test]
fn a_clone_is_a_private_copy_made_without_following_links() {
    let (_temp, root, outside) = setup();
    std::fs::create_dir_all(root.path().join("src")).unwrap();
    std::fs::write(root.path().join("src/a.py"), "one\n").unwrap();
    let cloned = root.clone_file("src/a.py", false, ".earendel/blobs/x", true).unwrap();
    #[cfg(target_os = "macos")]
    assert_eq!(cloned, Some(4), "the temporary folder of this Mac is APFS");
    if cloned.is_some() {
        let blob = root.path().join(".earendel/blobs/x");
        assert_eq!(std::fs::read_to_string(&blob).unwrap(), "one\n");
        assert_eq!(blob.metadata().unwrap().permissions().mode() & 0o777, 0o600);
        std::fs::write(root.path().join("src/a.py"), "two\n").unwrap();
        assert_eq!(std::fs::read_to_string(&blob).unwrap(), "one\n", "the clone keeps the content it had");
        // The name exists: refused, the existing copy unchanged.
        assert!(root.clone_file("src/a.py", false, ".earendel/blobs/x", true).is_err());
        assert_eq!(std::fs::read_to_string(&blob).unwrap(), "one\n");
    }
    // A link, a link in a parent, a hard-linked file: refused, nothing created.
    std::os::unix::fs::symlink(&outside, root.path().join("src/link")).unwrap();
    assert_eq!(root.clone_file("src/link", false, ".earendel/blobs/l", true), Err(UNSAFE));
    std::os::unix::fs::symlink(outside.parent().unwrap(), root.path().join("up")).unwrap();
    assert_eq!(root.clone_file("up/outside", false, ".earendel/blobs/u", true), Err(UNSAFE));
    std::fs::hard_link(root.path().join("src/a.py"), root.path().join("src/b.py")).unwrap();
    assert_eq!(root.clone_file("src/b.py", false, ".earendel/blobs/h", true), Err(UNSAFE));
    for name in ["l", "u", "h"] {
        assert!(!root.path().join(".earendel/blobs").join(name).exists());
    }
    assert_eq!(std::fs::read_to_string(&outside).unwrap(), "unchanged");
}

/// 0.5.0: a job's starting snapshot is one clone per entry at the top of the project: folders with
/// everything below them, links (to a file or a folder outside) as links, the skipped names left out.
#[test]
fn a_tree_snapshot_clones_the_top_entries_and_never_follows_a_link() {
    let (temp, root, outside) = setup();
    let outside_dir = temp.0.join("outside-dir");
    std::fs::create_dir_all(outside_dir.join("deep")).unwrap();
    std::fs::write(outside_dir.join("deep/x"), "outside\n").unwrap();
    std::fs::create_dir_all(root.path().join("src/deep")).unwrap();
    std::fs::create_dir_all(root.path().join(".earendel")).unwrap();
    std::fs::write(root.path().join("src/deep/a.py"), "one\n").unwrap();
    std::fs::write(root.path().join("top.txt"), "top\n").unwrap();
    std::os::unix::fs::symlink(&outside_dir, root.path().join("dirlink")).unwrap();
    std::os::unix::fs::symlink(&outside, root.path().join("filelink")).unwrap();
    let cloned = root.clone_tree(".earendel/snapshots/j1", |name| name == ".earendel").unwrap();
    let snap = root.path().join(".earendel/snapshots/j1");
    #[cfg(target_os = "macos")]
    assert_eq!(cloned, Some(4), "the temporary folder of this Mac is APFS");
    if cloned.is_none() {
        return;
    }
    assert_eq!(std::fs::read_to_string(snap.join("src/deep/a.py")).unwrap(), "one\n");
    assert_eq!(std::fs::read_to_string(snap.join("top.txt")).unwrap(), "top\n");
    assert!(!snap.join(".earendel").exists());
    for link in ["dirlink", "filelink"] {
        assert!(snap.join(link).symlink_metadata().unwrap().file_type().is_symlink(), "{link} stays a link");
    }
    std::fs::write(root.path().join("src/deep/a.py"), "two\n").unwrap();
    assert_eq!(std::fs::read_to_string(snap.join("src/deep/a.py")).unwrap(), "one\n");
    assert_eq!(std::fs::read_to_string(outside_dir.join("deep/x")).unwrap(), "outside\n");
    assert_eq!(std::fs::read_dir(&outside_dir).unwrap().count(), 1, "nothing written outside");
}
