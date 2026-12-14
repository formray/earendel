//! Workspace path validation: `Workspace._parts` and the name rules around it.

use crate::WorkspaceError;

/// `_INTERNAL`: host-owned directory names a model path may never name.
pub const INTERNAL: &[&str] = &[
    ".earendel",
    ".earendel-tmp",
    "build",
    "__pycache__",
    "node_modules",
    "target",
];
/// `_SECRET_NAMES`
pub const SECRET_NAMES: &[&str] = &[
    "credentials",
    "secrets",
    "id_rsa",
    "id_ed25519",
    "id_dsa",
    "authorized_keys",
    "known_hosts",
    "keychain",
    "keychains",
];
/// `_SECRET_SUFFIXES`
pub const SECRET_SUFFIXES: &[&str] = &[".pem", ".key", ".p12", ".pfx", ".keychain", ".keychain-db"];

/// `pathlib.PurePath(name).suffix` for one component (no `/`), CPython 3.12 (D6): from the last
/// `.` when it is neither the first nor the last character (`'foo.'` has none, `'..x'` has `'.x'`).
/// Python 3.13+ changed this rule; the app ships 3.12.
pub fn py_suffix(name: &str) -> &str {
    match name.rfind('.') {
        Some(i) if 0 < i && i + 1 < name.len() => &name[i..],
        _ => "",
    }
}

/// `pathlib.PurePath(name).stem` for one component (no `/`), CPython 3.12: the name before
/// [`py_suffix`], or the whole name when it has no suffix.
pub fn py_stem(name: &str) -> &str {
    match name.rfind('.') {
        Some(i) if 0 < i && i + 1 < name.len() => &name[..i],
        _ => name,
    }
}

/// Hidden names an ordinary project keeps among its sources (ignore lists, editor and linter
/// settings, CI, an example environment without values): written and listed like any source
/// (audit 2026-11-29: every dotfile was refused). `.npmrc` is not here: it may hold a registry
/// token, and a name cannot say whether it does.
pub const ORDINARY_DOTFILES: &[&str] = &[
    ".gitignore", ".gitattributes", ".gitkeep", ".dockerignore", ".editorconfig", ".prettierignore", ".eslintignore",
    ".nvmrc", ".node-version", ".python-version", ".ruby-version", ".tool-versions", ".flake8", ".pylintrc",
    ".babelrc", ".browserslistrc", ".clang-format", ".clang-tidy", ".rustfmt.toml", ".swiftlint.yml",
    ".pre-commit-config.yaml", ".gitlab-ci.yml", ".travis.yml", ".markdownlint.json", ".yamllint",
    ".env.example", ".env.sample", ".env.template", ".github",
];
/// Families of linter settings (`.eslintrc`, `.eslintrc.json`, `.prettierrc.yaml`…).
const ORDINARY_DOTFILE_PREFIXES: &[&str] = &[".eslintrc", ".prettierrc", ".stylelintrc", ".markdownlintrc"];
/// Program sources: one named after a secret (`secrets.py`, `credentials.js`) is code that reads
/// one, not the secret itself, so only the whole name of a data file (`credentials.json`) is refused.
/// Not `.sh` nor `.php` (review 2026-11-29): `secrets.sh` and `credentials.php` usually hold the
/// values themselves (`export TOKEN=...`, `$password = '...'`), so they stay refused like `.env`.
const SOURCE_SUFFIXES: &[&str] = &[
    ".py", ".js", ".mjs", ".cjs", ".ts", ".tsx", ".jsx", ".rs", ".go", ".rb", ".java", ".kt", ".swift", ".c", ".h",
    ".cc", ".cpp", ".hpp", ".cs",
];

/// True when a hidden name is one of [`ORDINARY_DOTFILES`] (case-insensitive, as the rest).
fn ordinary_dotfile(lower: &str) -> bool {
    ORDINARY_DOTFILES.contains(&lower)
        || ORDINARY_DOTFILE_PREFIXES.iter().any(|prefix| lower == *prefix || lower.strip_prefix(prefix).is_some_and(|rest| rest.starts_with('.')))
}

/// True when one path piece is refused outside internal (host) use: hidden files (but
/// [`ORDINARY_DOTFILES`]), `.env` files, host-owned directories, secret names (a program source
/// named after one is allowed) and secret suffixes (case-insensitive via Python `str.lower`).
pub fn restricted_piece(piece: &str) -> bool {
    // Python `str.lower()`: full Unicode lowercase with final-sigma context, the same mapping as
    // Rust's `str::to_lowercase` (both Unicode 17.0.0 on the development Mac; differential run).
    let lower = piece.to_lowercase();
    let suffix = py_suffix(&lower);
    (piece.starts_with('.') && !ordinary_dotfile(&lower))
        || INTERNAL.contains(&lower.as_str())
        || SECRET_NAMES.contains(&lower.as_str())
        || (SECRET_NAMES.contains(&py_stem(&lower)) && !SOURCE_SUFFIXES.contains(&suffix))
        || (lower.starts_with(".env") && !ordinary_dotfile(&lower))
        || SECRET_SUFFIXES.contains(&suffix)
}

/// `Workspace._parts(relative, internal)`: split a workspace-relative path into its pieces, or
/// refuse it. `unsafe_path` for anything that could leave the workspace or be ambiguous;
/// `restricted_file` (only when `internal` is false) for hidden, internal and secret names.
pub fn parts(relative: &str, internal: bool) -> Result<Vec<&str>, WorkspaceError> {
    // `len(relative) > 240` counts code points.
    if relative.is_empty()
        || relative.contains('\\')
        || relative.contains('\0')
        || relative.chars().count() > 240
        || relative.starts_with('/')
        || relative.contains(':')
    {
        return Err(WorkspaceError::UnsafePath);
    }
    let pieces: Vec<&str> = relative.split('/').collect();
    if pieces.iter().any(|piece| matches!(*piece, "" | "." | "..")) {
        return Err(WorkspaceError::UnsafePath);
    }
    if !internal && pieces.iter().any(|piece| restricted_piece(piece)) {
        return Err(WorkspaceError::RestrictedFile);
    }
    Ok(pieces)
}

/// The project paths of the open level, the person's own terminal (founder decision 2026-11-30):
/// any name a developer gives a project file (`.env`, `.vscode/settings.json`, `credentials.json`,
/// `cert.pem`), refused only when unsafe (outside the project, ambiguous) or in a folder the host or
/// the tools own ([`INTERNAL`]: the host's bookkeeping, build/, dependencies, caches).
pub fn open_parts(relative: &str) -> Result<Vec<&str>, WorkspaceError> {
    let pieces = parts(relative, true)?;
    if pieces.iter().any(|piece| INTERNAL.contains(&piece.to_lowercase().as_str())) {
        return Err(WorkspaceError::RestrictedFile);
    }
    Ok(pieces)
}

/// Hidden folders the tools of a project generate (a repository and its worktree lanes, a venv, caches): an open level's
/// listing does not walk them, as it does not walk [`INTERNAL`].
pub const GENERATED_HIDDEN: &[&str] = &[
    ".git", ".worktrees", ".hg", ".svn", ".venv", ".cache", ".next", ".nuxt", ".svelte-kit", ".turbo", ".parcel-cache",
    ".pytest_cache", ".mypy_cache", ".ruff_cache", ".tox", ".gradle", ".idea", ".vercel", ".expo", ".yarn", ".pnpm-store",
];

#[cfg(test)]
mod tests {
    use super::*;

    /// A main checkout's worktree lanes (`.worktrees/<slug>`, contract §4.9) are other folders with
    /// their own jobs: never in its snapshot or its listing, as its `.git` is not.
    #[test]
    fn worktree_lanes_are_outside_the_main_checkouts_snapshot_and_listing() {
        assert!(GENERATED_HIDDEN.contains(&".worktrees") && GENERATED_HIDDEN.contains(&".git"));
        assert!(crate::files::outside_snapshot(".worktrees"));
    }

    /// tests/test_developer_workspace.py::FileSafety::test_paths_secrets_and_internal_names_fail_without_touching_outside
    /// (the path half; the "outside unchanged" half is in fsops tests).
    #[test]
    fn at_the_open_level_any_project_name_is_written_but_never_outside_or_in_the_hosts_folders() {
        for path in [".gitignore", ".env", ".env.local", ".env.example", ".eslintrc", ".github/workflows/ci.yml", ".vscode/settings.json", "credentials.json", "cert.pem", "src/.prettierrc.cjs"] {
            assert!(open_parts(path).is_ok(), "{path}");
        }
        for path in ["../outside", "/tmp/x", "a/../../b", ".earendel/history/a", ".earendel-tmp/x", "build/app", "node_modules/a", "target/a", "a:b"] {
            assert!(open_parts(path).is_err(), "{path}");
        }
    }

    #[test]
    fn paths_secrets_and_internal_names_fail() {
        for path in [
            "../outside",
            "/tmp/x/outside",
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
            assert!(parts(path, false).is_err(), "{path}");
        }
        assert_eq!(parts("src/main.rs", false), Ok(vec!["src", "main.rs"]));
        assert_eq!(
            parts(".earendel/history/a", true),
            Ok(vec![".earendel", "history", "a"])
        );
        assert_eq!(parts("a//b", true), Err(WorkspaceError::UnsafePath));
        assert_eq!(
            parts("ID_RSA.pub", false),
            Err(WorkspaceError::RestrictedFile)
        );
        // Kelvin sign lowercases to ASCII k, as in Python.
        assert_eq!(
            parts("\u{212A}eychain", false),
            Err(WorkspaceError::RestrictedFile)
        );
        assert_eq!(parts(&"a".repeat(240), false).map(|p| p.len()), Ok(1));
        assert_eq!(
            parts(&"\u{e9}".repeat(241), false),
            Err(WorkspaceError::UnsafePath)
        );
    }

    /// Audit 2026-11-29: every dotfile, `.env.example`, `secrets.py` and `credentials.js` were
    /// refused, so a project's own `.gitignore` or CI file could not be written. Known harmless
    /// dotfiles and a source file named after a secret are ordinary files; `.env`, keys and the
    /// host's folders stay refused.
    #[test]
    fn ordinary_project_dotfiles_and_secret_named_sources_are_writable() {
        for path in [
            ".gitignore",
            "web/.gitignore",
            ".gitattributes",
            ".dockerignore",
            ".editorconfig",
            ".eslintrc.json",
            ".eslintrc",
            ".prettierrc",
            ".prettierrc.yaml",
            ".github/workflows/ci.yml",
            ".env.example",
            ".env.sample",
            "secrets.py",
            "app/credentials.js",
            "credentials.ts",
            "src/secrets.rs",
            "deploy.sh",
            "index.php",
        ] {
            assert_eq!(parts(path, false).map(|p| p.len()), Ok(path.split('/').count()), "{path}");
        }
        for path in [
            ".env",
            ".env.local",
            "config/.env.production",
            ".npmrc",
            ".git/config",
            ".ssh/id_rsa",
            ".earendel/x",
            ".venv/bin/python",
            "credentials",
            "credentials.json",
            "secrets.yaml",
            "id_rsa",
            "ID_RSA.pub",
            "server.key",
            "cert.pem",
            // A shell or PHP file named after a secret usually holds the values themselves
            // (`export TOKEN=...`, `$password = '...'`), not code that reads them (review 2026-11-29).
            "secrets.sh",
            "deploy/credentials.sh",
            "secrets.php",
            "config/credentials.php",
        ] {
            assert_eq!(parts(path, false), Err(WorkspaceError::RestrictedFile), "{path}");
        }
        // The folders no listing walks stay unwalked.
        for name in [".git", ".venv", ".pytest_cache", ".earendel"] {
            assert!(restricted_piece(name), "{name}");
        }
        assert!(!restricted_piece(".github"));
    }

    #[test]
    fn pathlib_suffix_and_stem() {
        for (name, stem, suffix) in [
            ("a.", "a.", ""),
            ("a..", "a..", ""),
            ("...", "...", ""),
            ("a...pem", "a..", ".pem"),
            (".pem", ".pem", ""),
            ("..x", ".", ".x"),
            ("foo.", "foo.", ""),
            (".a.b", ".a", ".b"),
            ("a.keychain-db", "a", ".keychain-db"),
            ("id_rsa.pub", "id_rsa", ".pub"),
            ("a.b c", "a", ".b c"),
            ("ab", "ab", ""),
            ("..", "..", ""),
        ] {
            assert_eq!((py_stem(name), py_suffix(name)), (stem, suffix), "{name}");
        }
    }
}
