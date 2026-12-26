//! How open a job's terminal is (founder decision 2026-11-26, ROADMAP Now 9).
//!
//! `Strict` is the workspace as it was: commands write only in build/, start only the listed
//! programs, and a project file changed by a command is a failure. The chat's sandbox and this
//! crate's own tests keep it as their default; a job, the bench and the job tests run `Open` unless
//! they name a level (2026-11-30). A job runs in one of the other two, chosen by the person in
//! Settings › Security:
//!
//! - `Protected`: a normal terminal inside the project folder. Commands write
//!   anywhere in the project, start any program of the Mac (`cargo`, `pytest`, `npx`, `git`…),
//!   and `python3`, `pip` and `pytest` are the project's one Python (`build/venv`). Outside stays
//!   closed by the same deny-default sandbox: no network but the leased loopback ports and the
//!   registry proxy's port (pip, npm and cargo reach the official registries through it while the
//!   Mac is online, [`crate::registry_proxy`]; the offline mirror otherwise), nothing read or
//!   written outside the project and the tool folders.
//! - `Open` (the default, [`DEFAULT_LEVEL`]): the person's shell environment, PATH and tools
//!   with private temporary storage and protection for existing shared temporary files.
//!
//! «Ask» is `Protected` here; the job asks the person and runs the one command in `Open`.
//!
//! What a command leaves in the project is not refused but looked at: [`skipped_folder`] names
//! the folders no listing walks, and files that are not sources (a picture, a database) are
//! listed apart (`Workspace::other_files`) so the journal can show and undo them.

use std::collections::{BTreeMap, BTreeSet};

use crate::policy::{quote, Host, Options, PyPath, Writes};
use crate::WorkspaceError;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Terminal {
    #[default]
    Strict,
    Protected,
    Open,
}

/// The level of a job whose person never chose one (`terminal_level` absent or unknown in
/// arc-settings.json): the open terminal (founder decision 2026-11-29, after a day of bugs caused by
/// the fence; it was "protected"). The Settings page (packaging/ArcSettings.swift) uses the same word.
/// 2026-11-30, founder: the terminal is the Mac's; the fenced levels are opt-in only. The app, the
/// bench runner and every test that names no level run here (guarded by
/// `job_tests::the_default_terminal_is_the_open_one`).
pub const DEFAULT_LEVEL: &str = "open";

/// Open still permits ordinary writes outside the project. Programs can create
/// new temporary files, but may not overwrite or unlink existing entries in
/// either shared macOS temp tree. Enforce at the filesystem operation, including
/// relative paths, symlinks and child interpreters. Only exempt a project rooted
/// strictly below a shared tree, never the tree itself or an ancestor.
pub(crate) fn open_scratch_policy(project: &std::path::Path) -> String {
    let mut profile = String::from("(version 1)\n(allow default)\n");
    for shared in ["/private/tmp", "/private/var/tmp"] {
        let filter = format!("(subpath {})", quote(shared));
        let filter = match project.strip_prefix(shared) {
            Ok(relative) if !relative.as_os_str().is_empty() => {
                format!("(require-all {filter} (require-not (subpath {})))", quote(&project.to_string_lossy()))
            }
            _ => filter,
        };
        profile.push_str(&format!(
            "(deny file-write-unlink file-write-data file-write-mode file-write-owner file-write-flags file-write-xattr {filter})\n"
        ));
    }
    profile
}

/// Open allows lookups by default. Reserve only the host's synthetic run
/// names, then allow precisely this service's marker. Its sandbox now passes
/// both checks in sweep_marker: its own name allowed and a control denied.
pub(crate) fn open_service_policy(project: &std::path::Path, private: &std::path::Path) -> String {
    let mut profile = open_scratch_policy(project);
    profile.push_str(&format!(
        "(deny mach-lookup (global-name-prefix {}))\n{}\n",
        quote(crate::policy::RUN_MARKER_PREFIX),
        crate::policy::run_marker_line(&private.to_string_lossy()),
    ));
    profile
}

impl Terminal {
    /// The setting's value (`terminal_level` in arc-settings.json): "protected", "ask" (protected
    /// here) or "open"; anything else is the default, [`DEFAULT_LEVEL`].
    pub fn of_setting(value: &str) -> Terminal {
        match value {
            "protected" | "ask" => Terminal::Protected,
            _ => Terminal::Open,
        }
    }

    /// What a command record names as its backend.
    pub fn backend(self) -> &'static str {
        match self {
            Terminal::Strict => "sandbox",
            Terminal::Protected => "protected",
            Terminal::Open => "open",
        }
    }

    /// Commands may change the project, so listings skip what they cannot hold instead of failing.
    pub fn tolerant(self) -> bool {
        self != Terminal::Strict
    }
}

/// Folders a tolerant listing never walks: what tools generate (dependencies, build output,
/// caches) and hidden folders. The same names `paths::restricted_piece` refuses to the writer.
pub fn skipped_folder(name: &str) -> bool {
    crate::paths::restricted_piece(name) || matches!(name, "venv" | "env" | "dist-packages" | "site-packages")
}

/// The size of one source in a project whose commands may write in it (or ever did): a text file up
/// to this size is listed, read and written like any source, however many the project holds; a
/// larger one is followed apart (`other_files`) and reached with commands. There is no count or
/// total: a project holds what it needs (audit 2026-11-29: 128, then 1024 files hid the rest), and
/// what is bounded is what one message to the model carries (the job pages its listings). Contents
/// are hashed once per change of a file's size, times and inode, not at every listing.
pub const TOLERANT_MAX_FILE_BYTES: usize = 8 * 1024 * 1024;

/// A file other than a source is followed by its content up to this size, by its size and time past it.
pub const MAX_OTHER_HASH_BYTES: u64 = 32 * 1024 * 1024;

/// Programs that exist only to act on the Mac or to gain rights: refused by name in `Protected`,
/// though the sandbox would stop what they try (no Apple events, no launch services, no network but
/// the registry proxy, which relays only the package registries).
const CLOSED_PROGRAMS: &[&str] = &[
    "/bin/launchctl", "/usr/bin/osascript", "/usr/bin/open", "/usr/bin/sudo", "/usr/bin/su", "/usr/bin/login",
    "/usr/bin/crontab", "/usr/bin/at", "/usr/bin/batch", "/usr/bin/security", "/usr/bin/pbcopy", "/usr/bin/pbpaste",
    "/usr/bin/say", "/usr/sbin/screencapture", "/usr/bin/shortcuts", "/usr/bin/automator", "/usr/bin/tccutil",
    "/usr/sbin/diskutil", "/usr/bin/hdiutil", "/usr/bin/ssh", "/usr/bin/scp", "/usr/bin/sftp",
];

/// Where the Mac keeps its programs: any of them may start in `Protected`.
const PROGRAM_FOLDERS: &[&str] = &[
    "/bin", "/usr/bin", "/sbin", "/usr/sbin", "/usr/libexec", "/opt/homebrew/Cellar", "/opt/homebrew/opt",
    "/opt/homebrew/bin", "/opt/homebrew/lib", "/Library/Developer/CommandLineTools",
];

/// What `Protected` reads beyond the strict sandbox: the rest of the system's programs, the names
/// file (`localhost` did not resolve without it, collaudo 2026-11-26) and the time zone.
const PROTECTED_READS: &[&str] = &["/bin", "/sbin", "/usr/sbin", "/opt/homebrew/share", "/private/var/db/timezone"];
/// The two Xcode entries are what `/usr/bin/cc` and `/usr/bin/git` (shims of the developer tools)
/// read to find the tools and the accepted licence; without them they stop with exit 69.
const PROTECTED_READ_FILES: &[&str] = &[
    "/private/etc/hosts", "/private/etc/localtime", "/private/etc/shells", "/private/etc/paths",
    "/Library/Preferences/com.apple.dt.Xcode.plist", "/private/var/db/xcode_select_link",
];

/// The profile of a command in `Protected`: the strict policy with writes in the whole project,
/// and exec of the Mac's programs, of `programs` (the shims' real paths) and of the tool folders
/// `roots` (a rustup toolchain, node's own folder), which are read too.
pub fn protected_policy<S: AsRef<str>>(
    host: &Host,
    private: &str,
    programs: &[S],
    roots: &[String],
    test_ports: &[i64],
    registries: Option<u16>,
) -> Result<String, WorkspaceError> {
    let options = Options { children: true, writes: Writes::Project, test_ports: test_ports.to_vec(), ..Options::default() };
    let mut lines = vec![crate::policy::policy(host, private, &options)?];
    let subpaths = |paths: &[&str]| paths.iter().map(|p| format!("(subpath {})", quote(p))).collect::<Vec<_>>().join(" ");
    let literals = |paths: &[&str]| paths.iter().map(|p| format!("(literal {})", quote(p))).collect::<Vec<_>>().join(" ");
    // npm and npx are scripts of npm's own package beside node: that folder is read (as in the strict shell).
    let npm: BTreeSet<String> = programs
        .iter()
        .filter_map(|path| {
            let path = path.as_ref();
            let package = path.strip_suffix("/bin/npm-cli.js").or_else(|| path.strip_suffix("/bin/npx-cli.js"))?;
            package.ends_with("/node_modules/npm").then(|| package.to_owned())
        })
        .collect();
    let mut reads: Vec<String> = PROTECTED_READS.iter().map(|p| (*p).to_owned()).collect();
    reads.extend(npm);
    reads.extend(roots.iter().cloned());
    let reads: Vec<&str> = reads.iter().map(String::as_str).collect();
    lines.push(format!("(allow file-read* {} {})", subpaths(&reads), literals(PROTECTED_READ_FILES)));
    let mut exec: Vec<String> = PROGRAM_FOLDERS.iter().map(|p| (*p).to_owned()).collect();
    exec.extend(roots.iter().cloned());
    let exec: Vec<&str> = exec.iter().map(String::as_str).collect();
    let mut named: Vec<&str> = programs.iter().map(AsRef::as_ref).collect();
    named.sort_unstable();
    named.dedup();
    lines.push(format!("(allow process-exec {} {})", subpaths(&exec), literals(&named)));
    lines.extend(PROTECTED_DEVICES.iter().map(|line| (*line).to_owned()));
    lines.extend(PROTECTED_PROCESSES.iter().map(|line| (*line).to_owned()));
    lines.extend(PROTECTED_IPC.iter().map(|line| (*line).to_owned()));
    // The registry proxy's one loopback port, when pip, npm and cargo download from the registries.
    lines.extend(registries.map(crate::registry_proxy::policy_lines).unwrap_or_default());
    lines.push(format!("(deny process-exec {})", literals(CLOSED_PROGRAMS)));
    Ok(lines.join("\n"))
}

/// The devices that name what a process already holds (its standard streams, its descriptors, its
/// terminal if it has one) and the zero device: `tee /dev/stderr`, `cat /dev/stdin`, process
/// substitution (`<(…)`, /dev/fd/N) and `head -c N /dev/zero` failed with «Operation not
/// permitted» (audit 2026-11-29). None of them reaches a file of the Mac. /dev/tty fails as on any
/// Mac when the job has no terminal («Device not configured»).
const PROTECTED_DEVICES: &[&str] = &[
    "(allow file-read* file-write* (literal \"/dev/stdin\") (literal \"/dev/stdout\") (literal \"/dev/stderr\") (literal \"/dev/tty\") (literal \"/dev/dtracehelper\") (subpath \"/dev/fd\"))",
    "(allow file-read* (literal \"/dev/zero\"))",
];

/// Signals and process facts within the run's own sandbox: a script stops a server its subshell
/// started (only direct children could be signalled), and `lsof -p`, `kill`, `jobs` see the run's
/// processes (audit 2026-11-29). Each run has its own sandbox, so neither reaches another run (the
/// background command beside it) or any other process of the Mac. `ps` is setuid, which no
/// sandboxed process may start, and `pgrep`/`pkill` ask the system for every process of the Mac:
/// both stay unavailable, and the job's note says so.
const PROTECTED_PROCESSES: &[&str] = &["(allow signal (target same-sandbox))", "(allow process-info* (target same-sandbox))"];

/// POSIX semaphores by any name, and shared memory by the names Python's multiprocessing (`/psm_`
/// segments) and joblib's loky (`/loky-`) give it: without them a Lock, Pool, Queue or SharedMemory
/// failed with PermissionError (audit 2026-11-29). A semaphore carries no data and another app's
/// could only be waited on by its exact name, so any program's own semaphores work. Shared memory
/// stays by name: a segment is data, and with an unrestricted rule a command could read another
/// app's segment (a database's) by its name, which the real-sandbox test shows. A program that
/// names its own segment otherwise is told why it was refused and what to use instead (the job's
/// `terminal_limit_note`).
const PROTECTED_IPC: &[&str] = &[
    "(allow ipc-posix-sem)",
    "(allow ipc-posix-shm (ipc-posix-name-prefix \"/psm_\") (ipc-posix-name-prefix \"/loky-\"))",
];

/// The PATH of a command in `Protected` and `Open`: the project's Python and node programs first,
/// then `shims` (the host's own python3, node, cargo…), then `rest`.
pub fn path(root: &str, shims: Option<&str>, rest: &str) -> String {
    let root = PyPath::new(root);
    let mut dirs = vec![
        root.join(crate::offline::VENV).join("bin").as_string(),
        root.join("node_modules/.bin").as_string(),
        root.join(crate::offline::NODE_PREFIX).join("node_modules/.bin").as_string(),
    ];
    dirs.extend(shims.map(str::to_owned));
    dirs.push(rest.to_owned());
    dirs.join(":")
}

/// The PATH of the person's own shell as their Terminal has it (asked once, [`person_environment`]),
/// with the usual folders after it (audit 2026-11-29: nvm, pyenv and conda add their folders in
/// ~/.zshrc, which a login shell alone skips). If the shell cannot be asked, the PATH a login shell
/// prints, then the usual folders alone.
pub fn person_path() -> String {
    static PATH: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    PATH.get_or_init(|| {
        let asked = person_environment()
            .and_then(|vars| vars.iter().find(|(k, _)| k == "PATH").map(|(_, v)| v.clone()))
            .or_else(|| {
                let script = format!("printf '%s' '{PATH_MARK}'\"$PATH\"'{PATH_MARK}'");
                let base = session_base();
                let pairs: Vec<(&str, &str)> = base.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
                crate::host::run(&["/bin/zsh", "-l", "-c", &script], Some(&pairs), std::time::Duration::from_secs(10))
                    .ok()
                    .filter(|out| out.code == 0)
                    .and_then(|out| String::from_utf8(out.stdout).ok())
                    .and_then(|text| marked_path(&text))
            })
            .unwrap_or_default();
        let home = crate::workspace::home();
        let mut dirs: Vec<String> = Vec::new();
        for dir in asked.split(':').filter(|d| d.starts_with('/')) {
            if !dirs.iter().any(|d| d == dir) {
                dirs.push(dir.to_owned());
            }
        }
        for usual in [format!("{home}/.cargo/bin"), "/opt/homebrew/bin".into(), "/usr/local/bin".into(), "/usr/bin".into(), "/bin".into(), "/usr/sbin".into(), "/sbin".into()] {
            if !dirs.contains(&usual) {
                dirs.push(usual);
            }
        }
        dirs.join(":")
    })
    .clone()
}

/// The variables a Terminal window starts its shell with (macOS's session: home, user, shell,
/// temporary folder, language) and the system PATH: the person's startup files add the rest. The
/// host's own additions (the app puts its bundled Python first on the host's PATH) never leak in.
fn session_base() -> Vec<(String, String)> {
    let mut base = vec![("HOME".to_owned(), crate::workspace::home()), ("PATH".to_owned(), "/usr/bin:/bin:/usr/sbin:/sbin".to_owned())];
    for (key, value) in std::env::vars() {
        let session = matches!(key.as_str(), "USER" | "LOGNAME" | "SHELL" | "TMPDIR" | "LANG" | "SSH_AUTH_SOCK" | "__CF_USER_TEXT_ENCODING") || key.starts_with("LC_");
        if session {
            base.push((key, value));
        }
    }
    base
}

/// The whole environment of the person's own shell as their Terminal has it, asked once: a login and
/// interactive zsh started from [`session_base`], so ~/.zprofile and ~/.zshrc both run (NVM_DIR,
/// CARGO_HOME, SSL_CERT_FILE, JAVA_HOME, PYENV_ROOT… as they set them). What the startup files print
/// is ignored: the variables are read between two markers. Without the shell's own bookkeeping
/// (PWD, OLDPWD, SHLVL, _). None when the shell fails or takes longer than [`PERSON_SHELL_SECONDS`].
pub fn person_environment() -> Option<Vec<(String, String)>> {
    static VARS: std::sync::OnceLock<Option<Vec<(String, String)>>> = std::sync::OnceLock::new();
    VARS.get_or_init(|| {
        let script = format!("printf '%s' '{PATH_MARK}'; /usr/bin/env -0; printf '%s' '{PATH_MARK}'");
        let base = session_base();
        let pairs: Vec<(&str, &str)> = base.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
        let out = crate::host::run(&["/bin/zsh", "-li", "-c", &script], Some(&pairs), std::time::Duration::from_secs(PERSON_SHELL_SECONDS)).ok().filter(|out| out.code == 0)?;
        marked_environment(&String::from_utf8_lossy(&out.stdout))
    })
    .clone()
}

/// How long the person's shell may take to start, once per host (measured 2026-11-29 on the
/// founder's Mac: 7.7 s with nvm, rbenv, gcloud and oh-my-zsh; 10 s was missed under load, and nvm's
/// node was then not found).
const PERSON_SHELL_SECONDS: u64 = 30;

/// The `env -0` listing a shell printed between two [`PATH_MARK`]s, without the shell's bookkeeping.
fn marked_environment(output: &str) -> Option<Vec<(String, String)>> {
    let start = output.find(PATH_MARK)? + PATH_MARK.len();
    let length = output[start..].find(PATH_MARK)?;
    let vars: Vec<(String, String)> = output[start..start + length]
        .split('\0')
        .filter_map(|entry| entry.split_once('='))
        .filter(|(key, _)| !key.is_empty() && !matches!(*key, "PWD" | "OLDPWD" | "SHLVL" | "_"))
        .map(|(key, value)| (key.to_owned(), value.to_owned()))
        .collect();
    vars.iter().any(|(key, _)| key == "PATH").then_some(vars)
}

/// The PATH of an open command: the person's own ([`person_path`]), then the bin folders of the Node
/// and Rust Earendel downloaded (the toolchain pack, [`crate::toolchains`]) when they are there, so a
/// Mac without them still finds them, and a Mac with them uses its own first.
pub fn open_path() -> String {
    let pack = crate::toolchains::pack_dir();
    let mut dirs = vec![person_path()];
    for name in ["node", "cargo", "rustc"] {
        let dir = crate::toolchains::pack_tool(&pack, name).and_then(|tool| std::path::Path::new(&tool).parent().map(|d| d.to_string_lossy().into_owned()));
        if let Some(dir) = dir.filter(|d| !dirs.iter().any(|x| x.split(':').any(|p| p == d))) {
            dirs.push(dir);
        }
    }
    dirs.join(":")
}

/// The environment of an open command: the person's own shell's ([`person_environment`]; the host's,
/// when the shell could not be asked), with [`open_path`] as PATH, less the host's own variables and
/// anything named like a key or token ([`crate::exec::open_env_withheld`]).
pub fn open_environment() -> Vec<(String, String)> {
    let mut vars = person_environment().unwrap_or_else(|| {
        std::env::vars_os().map(|(k, v)| (k.to_string_lossy().into_owned(), v.to_string_lossy().into_owned())).collect()
    });
    vars.retain(|(key, _)| !crate::exec::open_env_withheld(key) && key != "PATH");
    vars.push(("PATH".to_owned(), open_path()));
    vars
}

const PATH_MARK: &str = "@@earendel-path@@";

/// The PATH a shell printed between two [`PATH_MARK`]s, whatever its startup files printed around it.
fn marked_path(output: &str) -> Option<String> {
    let start = output.find(PATH_MARK)? + PATH_MARK.len();
    let length = output[start..].find(PATH_MARK)?;
    Some(output[start..start + length].to_owned()).filter(|path| !path.is_empty())
}

/// The Mac's own folders on a `Protected` PATH, after the project's and the host's. Homebrew's
/// folder is not among them: what it holds may need a daemon or the home folder, which the wall
/// refuses (live 2026-11-27: jest found Homebrew's `watchman`, whose warnings hid every test
/// result and the model looped). A Homebrew program still starts by its full path, and the open
/// terminal has the person's whole PATH.
pub const SYSTEM_PATH: &str = "/usr/bin:/bin:/usr/sbin:/sbin";

/// Where git keeps its `--global` settings for a project's protected commands: in the project's
/// own temporary folder, which commands may write and every command of the project reads again
/// (HOME is a private folder made for each command and removed after it, so `git commit` had no
/// identity and `git config --global` was lost: audit 2026-11-29).
pub const GIT_CONFIG: &str = ".earendel-tmp/git/config";

/// A real git binary, never the /usr/bin/git shim: on a Mac without the developer tools the shim
/// opens the dialog that offers to install them.
const GIT_BINARIES: &[&str] = &[
    "/Library/Developer/CommandLineTools/usr/bin/git",
    "/Applications/Xcode.app/Contents/Developer/usr/bin/git",
    "/opt/homebrew/bin/git",
    "/usr/local/bin/git",
];

/// The person's own git name and email (`git config --global` in their real home), asked once
/// with a real git ([`GIT_BINARIES`]); a neutral identity when they have none or there is no git.
pub fn git_identity() -> (String, String) {
    static IDENTITY: std::sync::OnceLock<(String, String)> = std::sync::OnceLock::new();
    IDENTITY
        .get_or_init(|| {
            let home = crate::workspace::home();
            let git = GIT_BINARIES.iter().find(|path| crate::workspace::executable_file(path));
            let ask = |key: &str| {
                let git = git?;
                crate::host::run(&[git, "config", "--global", "--get", key], Some(&[("PATH", "/usr/bin:/bin"), ("HOME", home.as_str())]), std::time::Duration::from_secs(5))
                    .ok()
                    .filter(|out| out.code == 0)
                    .and_then(|out| String::from_utf8(out.stdout).ok())
                    .map(|text| text.trim().to_owned())
                    .filter(|text| !text.is_empty() && !text.contains('\n'))
            };
            (ask("user.name").unwrap_or_else(|| "Earendel".into()), ask("user.email").unwrap_or_else(|| "earendel@localhost".into()))
        })
        .clone()
}

/// The value of `GIT_CONFIG_GLOBAL` for a protected command in `root`: [`GIT_CONFIG`], made with the
/// person's identity ([`git_identity`]) the first time and kept as commands leave it. None when it
/// cannot be made (git then behaves as before).
pub fn git_config(root: &crate::fsops::Root) -> Option<String> {
    let path = root.path().join(GIT_CONFIG);
    if !path.is_file() {
        let (name, email) = git_identity();
        let quote = |text: &str| text.replace('\\', "\\\\").replace('"', "\\\"");
        let text = format!("[user]\n\tname = \"{}\"\n\temail = \"{}\"\n", quote(&name), quote(&email));
        root.mkdir(".earendel-tmp/git").ok()?;
        root.atomic(GIT_CONFIG, text.as_bytes(), true, 0o600).ok()?;
    }
    Some(PyPath::new(&path.to_string_lossy()).as_string())
}

/// Scripts put among the shims so `pip` and `pytest` are always the project Python's, never
/// Apple's or Homebrew's (two Pythons: 13 failed commands on 2026-11-26).
pub fn python_shims() -> BTreeMap<&'static str, &'static str> {
    BTreeMap::from([
        ("pip", "#!/bin/sh\nexec python3 -m pip \"$@\"\n"),
        ("pip3", "#!/bin/sh\nexec python3 -m pip \"$@\"\n"),
        ("pytest", "#!/bin/sh\nexec python3 -m pytest \"$@\"\n"),
    ])
}

fn toml_string(text: &str) -> String {
    format!("\"{}\"", text.replace('\\', "\\\\").replace('"', "\\\""))
}

/// `$CARGO_HOME/config.toml` of a `Protected` command: crates come from the offline mirror when
/// it is there, never from the network, with the host's rustc and linker.
pub fn cargo_config(vendor: Option<&str>, rustc: Option<&str>, linker: Option<&str>) -> String {
    let mut text = String::from("[net]\noffline = true\n");
    if let Some(vendor) = vendor {
        text.push_str(&format!(
            "[source.crates-io]\nreplace-with = \"earendel-offline\"\n[source.earendel-offline]\ndirectory = {}\n",
            toml_string(vendor)
        ));
    }
    if let Some(rustc) = rustc {
        text.push_str(&format!("[build]\nrustc = {}\n", toml_string(rustc)));
    }
    if let Some(linker) = linker {
        let arch = if cfg!(target_arch = "aarch64") { "aarch64" } else { "x86_64" };
        text.push_str(&format!("[target.{arch}-apple-darwin]\nlinker = {}\n", toml_string(linker)));
    }
    text
}

/// A command line that will use Python, pip or pytest: the project's Python must exist before it.
pub fn mentions_python(script: &str) -> bool {
    script
        .split(|c: char| !(c.is_ascii_alphanumeric() || c == '.' || c == '_'))
        .any(|w| w.starts_with("python") || w == "pip" || w == "pip3" || w == "pytest" || w.ends_with(".py"))
}

/// One shell word, quoted so a list of arguments runs as one command line.
pub fn shell_quote(word: &str) -> String {
    if !word.is_empty() && word.chars().all(|c| c.is_ascii_alphanumeric() || "-_./=:,+@%".contains(c)) {
        return word.to_owned();
    }
    format!("'{}'", word.replace('\'', "'\\''"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::policy::Tools;

    fn host() -> Host {
        Host { root: "/w/project".into(), tools: Tools { python: "/py/bin/python3".into(), ..Tools::default() }, lease_ports: vec![] }
    }

    /// Founder decision 2026-11-29: the open terminal is the default of a job; protected and «ask»
    /// stay for whoever chooses them. This test pinned «protected is the default» until then.
    #[test]
    fn the_setting_names_a_level_and_open_is_the_default() {
        assert_eq!(DEFAULT_LEVEL, "open");
        for value in ["protected", "ask"] {
            assert_eq!(Terminal::of_setting(value), Terminal::Protected, "{value}");
        }
        for value in ["open", "", "anything", DEFAULT_LEVEL] {
            assert_eq!(Terminal::of_setting(value), Terminal::Open, "{value}");
        }
        assert_eq!(Terminal::default(), Terminal::Strict, "a workspace nobody set stays as it was");
        assert!(!Terminal::Strict.tolerant() && Terminal::Protected.tolerant() && Terminal::Open.tolerant());
        assert_eq!((Terminal::Strict.backend(), Terminal::Protected.backend(), Terminal::Open.backend()), ("sandbox", "protected", "open"));
    }

    #[test]
    fn protected_writes_in_the_whole_project_and_stays_closed_outside() {
        let private = "/w/project/.earendel-tmp/run/command";
        let text = protected_policy(&host(), private, &["/py/bin/python3"], &["/tc/stable".to_string()], &[40001], None).unwrap();
        assert!(text.contains("(deny default)"));
        assert!(text.contains("(allow file-write* (subpath \"/w/project\") (subpath \"/w/project/.earendel-tmp/run/command\") (literal \"/dev/null\"))"), "{text}");
        // The host's folder and the copies of the person's data stay closed, after the allow.
        let write = text.find("(allow file-write* (subpath \"/w/project\")").unwrap();
        assert!(text.find("(deny file-write* (subpath \"/w/project/.earendel\"))").unwrap() > write);
        assert!(text.contains("(deny file-read* (subpath \"/w/project/.earendel/data\"))"));
        // No write rule names anything outside the project.
        for line in text.lines().filter(|l| l.starts_with("(allow file-write")) {
            for path in line.split('"').skip(1).step_by(2) {
                assert!(path.starts_with("/w/project") || path == "/dev/null", "{line}");
            }
        }
        // Network: the leased loopback ports only.
        let network: Vec<&str> = text.lines().filter(|l| l.contains("network")).collect();
        assert_eq!(network, ["(allow network-inbound (local tcp \"localhost:40001\"))", "(allow network-outbound (remote tcp \"localhost:40001\"))"]);
        // The Mac's programs start; the ones that act outside do not, and the denial comes last.
        assert!(text.contains("(subpath \"/usr/bin\")") && text.contains("(subpath \"/tc/stable\")"));
        let deny = text.lines().last().unwrap();
        assert!(deny.starts_with("(deny process-exec ") && deny.contains("\"/usr/bin/osascript\"") && deny.contains("\"/bin/launchctl\""), "{deny}");
        // Nothing of the home folder is read, but the offline libraries when they are on this Mac.
        let additions = crate::policy::read_additions();
        assert!(!text.lines().filter(|l| !additions.iter().any(|a| a == l)).any(|l| l.contains("/Users/")), "{text}");
        // POSIX semaphores and shared memory: only by the names Python and loky use.
        let ipc: Vec<&str> = text.lines().filter(|l| l.contains("ipc-posix")).collect();
        assert_eq!(ipc, PROTECTED_IPC, "{text}");
    }

    #[test]
    fn the_persons_path_is_read_between_its_markers() {
        let printed = format!("Welcome to oh-my-zsh\n{PATH_MARK}/Users/p/.nvm/versions/node/v24/bin:/usr/bin{PATH_MARK}\nbye");
        assert_eq!(marked_path(&printed).as_deref(), Some("/Users/p/.nvm/versions/node/v24/bin:/usr/bin"));
        assert_eq!(marked_path("no markers"), None);
        assert_eq!(marked_path(&format!("{PATH_MARK}{PATH_MARK}")), None);
        // On this Mac: the usual folders are always there, whatever the startup files do.
        let path = person_path();
        assert!(path.split(':').any(|d| d == "/usr/bin") && path.split(':').any(|d| d == "/bin"), "{path}");
    }

    #[test]
    fn the_persons_environment_is_read_between_its_markers() {
        let printed = format!("motd\n{PATH_MARK}PATH=/a:/b\0NVM_DIR=/h/.nvm\0PWD=/x\0SHLVL=2\0_=/usr/bin/env\0EQ=a=b\0{PATH_MARK}bye");
        assert_eq!(
            marked_environment(&printed),
            Some(vec![("PATH".into(), "/a:/b".into()), ("NVM_DIR".into(), "/h/.nvm".into()), ("EQ".into(), "a=b".into())])
        );
        assert_eq!(marked_environment(&format!("{PATH_MARK}A=1\0{PATH_MARK}")), None, "no PATH: not a shell's environment");
        // On this Mac: the person's shell is asked without the host's own variables.
        std::env::set_var("EARENDEL_ENV_PROBE", "host");
        let open = open_environment();
        assert!(!open.iter().any(|(k, _)| k.starts_with("EARENDEL_")), "{open:?}");
        assert_eq!(open.iter().filter(|(k, _)| k == "PATH").count(), 1);
        assert!(open_path().starts_with(&person_path()));
    }

    #[test]
    fn the_path_puts_the_projects_python_first() {
        let path = path("/w/p", Some("/w/p/.earendel/bin-1"), SYSTEM_PATH);
        assert_eq!(path, "/w/p/build/venv/bin:/w/p/node_modules/.bin:/w/p/build/node_modules/.bin:/w/p/.earendel/bin-1:/usr/bin:/bin:/usr/sbin:/sbin");
    }

    #[test]
    fn cargo_reads_the_mirror_and_never_the_network() {
        let text = cargo_config(Some("/m/cargo/vendor"), Some("/tc/bin/rustc"), Some("/usr/bin/clang"));
        assert!(text.starts_with("[net]\noffline = true\n"));
        assert!(text.contains("[source.crates-io]\nreplace-with = \"earendel-offline\"\n[source.earendel-offline]\ndirectory = \"/m/cargo/vendor\"\n"));
        assert!(text.contains("[build]\nrustc = \"/tc/bin/rustc\"\n") && text.contains("linker = \"/usr/bin/clang\"\n"));
        assert_eq!(cargo_config(None, None, None), "[net]\noffline = true\n");
    }

    /// With the registry proxy the protected profile adds exactly one outgoing loopback port (no
    /// inbound) and the certificate service; without it the network lines are the leased ports only.
    #[test]
    fn protected_reaches_the_registry_proxy_port_and_nothing_else() {
        let private = "/w/project/.earendel-tmp/run/command";
        let text = protected_policy(&host(), private, &["/py/bin/python3"], &[], &[40001], Some(41234)).unwrap();
        let network: Vec<&str> = text.lines().filter(|l| l.contains("network")).collect();
        assert_eq!(network, [
            "(allow network-inbound (local tcp \"localhost:40001\"))",
            "(allow network-outbound (remote tcp \"localhost:40001\"))",
            "(allow network-outbound (remote tcp \"localhost:41234\"))",
        ]);
        assert!(text.contains("(global-name \"com.apple.trustd.agent\")"));
        let without = protected_policy(&host(), private, &["/py/bin/python3"], &[], &[40001], None).unwrap();
        assert!(!without.contains("41234") && !without.contains("trustd"));
    }

    #[test]
    fn python_words_and_shell_words() {
        for script in ["python3 main.py", "pip list", "pytest -q", "./tool.py --x", "cd a && python -m venv v", "pip3 install x"] {
            assert!(mentions_python(script), "{script}");
        }
        for script in ["ls -la", "cargo build", "node app.js", "echo pipe | cat"] {
            assert!(!mentions_python(script), "{script}");
        }
        assert_eq!(shell_quote("main.py"), "main.py");
        assert_eq!(shell_quote("a b"), "'a b'");
        assert_eq!(shell_quote("it's"), "'it'\\''s'");
        assert_eq!(shell_quote(""), "''");
    }

    #[test]
    fn generated_and_hidden_folders_are_not_walked() {
        for name in ["node_modules", "target", ".git", ".venv", "__pycache__", "venv", "build", ".pytest_cache"] {
            assert!(skipped_folder(name), "{name}");
        }
        for name in ["src", "tests", "data", "docs"] {
            assert!(!skipped_folder(name), "{name}");
        }
    }
}
