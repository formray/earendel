//! `ChatSandbox`: the per-chat folder. Inputs in `build/in`, outputs in `build/out`, commands
//! run in `build/` through the chat's [`CommandWorkspace`].

use super::{safe_name, ChatError};
use earendel_sandbox::sweep::py_realpath;
use rustix::fs::{AtFlags, FileType, Mode, OFlags};
use serde_json::{json, Value};
use std::io::Read;
use std::os::fd::OwnedFd;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};

/// `[(safe name, bytes)]` of the files read from out/.
pub type Outputs = Vec<(String, Vec<u8>)>;

/// The workspace a chat sandbox drives: `developer_workspace.Workspace` (Python, in the bridge)
/// or `earendel_sandbox::Workspace` (the host).
pub trait CommandWorkspace {
    /// What `cancel_event` is for this workspace.
    type Cancel;
    /// `workspace.root`: the resolved root.
    fn root(&self) -> Result<PathBuf, ChatError>;
    /// `await workspace.run_command(argv, cancel_event=…, timeout=…, cwd=…, file_limit=…)`.
    fn run_command(&self, argv: &[String], cancel: Option<&Self::Cancel>, timeout: f64, cwd: &str, file_limit: u64) -> Result<Value, ChatError>;
    /// Install one Python package for this chat's commands (`build/venv`, which `python3` then runs
    /// in): the workspace's own `install_package`. A workspace that cannot says so.
    fn install(&self, package: &str, cancel: Option<&Self::Cancel>, timeout: f64) -> Result<Value, ChatError> {
        let _ = (cancel, timeout);
        Ok(json!({"ok": false, "reason": "install_unavailable", "package": package,
                  "detail": "packages cannot be installed for this chat's commands"}))
    }
}

/// The host's workspace (S2). Its `run_command` needs `&mut`, so it sits behind a lock.
impl CommandWorkspace for std::sync::Mutex<earendel_sandbox::Workspace> {
    type Cancel = earendel_sandbox::exec::Event;

    fn root(&self) -> Result<PathBuf, ChatError> {
        Ok(self.lock().unwrap_or_else(|e| e.into_inner()).root().to_path_buf())
    }

    fn run_command(&self, argv: &[String], cancel: Option<&Self::Cancel>, timeout: f64, cwd: &str, file_limit: u64) -> Result<Value, ChatError> {
        use earendel_sandbox::runs::{Argv, Input};
        let mut workspace = self.lock().unwrap_or_else(|e| e.into_inner());
        workspace
            .run_command(&Argv::Strings(argv.to_vec()), cancel, timeout, cwd, Some(file_limit as i128), &Input::None)
            .map(|report| report.to_json())
            .map_err(|error| match error {
                earendel_sandbox::workspace::Error::Os(errno) => ChatError::Os(format!("[Errno {errno}]")),
                other => ChatError::Value(other.to_string()),
            })
    }

    /// At the open level (the person's Settings, the default) the plain commands a person would type,
    /// with the network; at a fenced level `install_package` ([`install_for_level`]).
    fn install(&self, package: &str, cancel: Option<&Self::Cancel>, timeout: f64) -> Result<Value, ChatError> {
        let mut workspace = self.lock().unwrap_or_else(|e| e.into_inner());
        let level = earendel_sandbox::terminal::Terminal::of_setting(&crate::arc_settings::ArcSettings::current().terminal_level);
        let python = workspace.prerequisites().tools.python;
        let failed = std::cell::RefCell::new(None);
        let ws = std::cell::RefCell::new(&mut *workspace);
        let result = install_for_level(
            level,
            &python,
            package,
            &mut |line: &str| match ws.borrow_mut().run_shell_open(Some(line), cancel, timeout, &earendel_sandbox::runs::Input::None) {
                Ok(report) => (report.ok, format!("{}\n{}", report.stdout, report.stderr)),
                Err(error) => (false, error.to_string()),
            },
            &mut || match ws.borrow_mut().install_offline(package, "pip", cancel, timeout) {
                Ok(answer) => answer,
                Err(error) => {
                    *failed.borrow_mut() = Some(error);
                    json!({"ok": false})
                }
            },
        );
        match failed.into_inner() {
            Some(earendel_sandbox::workspace::Error::Os(errno)) => Err(ChatError::Os(format!("[Errno {errno}]"))),
            Some(other) => Err(ChatError::Value(other.to_string())),
            None => Ok(result),
        }
    }
}

/// How a chat command's missing package is installed at `level`. Open (the default, founder 2026-11-30):
/// a venv for this chat's commands made with the Python they run (`python`, so `python3` then runs in
/// it) and plain `pip install`, as in the person's Terminal; the fenced installer (`fenced`: the local
/// package copy) only when pip failed for lack of network. A fenced level: `fenced` alone.
/// `run(line)` runs a shell line in the chat's folder and answers (ok, output).
pub fn install_for_level(
    level: earendel_sandbox::terminal::Terminal,
    python: &str,
    package: &str,
    run: &mut dyn FnMut(&str) -> (bool, String),
    fenced: &mut dyn FnMut() -> Value,
) -> Value {
    if level != earendel_sandbox::terminal::Terminal::Open {
        return fenced();
    }
    let line = format!("{} -m venv build/venv && build/venv/bin/python -m pip install {}", pycompat::shlex::quote(python), pycompat::shlex::quote(package));
    let (ok, output) = run(&line);
    if ok {
        return json!({"ok": true, "package": package, "command": line});
    }
    let offline = ["NewConnectionError", "Failed to establish a new connection", "nodename nor servname", "Temporary failure in name resolution", "Network is unreachable", "No route to host"];
    if offline.iter().any(|sign| output.contains(sign)) {
        return fenced();
    }
    json!({"ok": false, "package": package, "command": line, "reason": "pip_failed", "output": pycompat::text::tail(&output, 1500)})
}

/// `read_outputs` limits (module constants; tests patch `MAX_TOTAL_OUTPUT_BYTES`).
#[derive(Debug, Clone, Copy)]
pub struct Limits {
    pub max_outputs: usize,
    pub max_file: u64,
    pub max_total: u64,
}

impl Default for Limits {
    fn default() -> Self {
        Limits { max_outputs: super::MAX_OUTPUTS, max_file: super::MAX_OUTPUT_FILE_BYTES, max_total: super::MAX_TOTAL_OUTPUT_BYTES }
    }
}

fn os(error: impl std::fmt::Display) -> ChatError {
    ChatError::Os(error.to_string())
}

fn unsafe_sandbox() -> ChatError {
    ChatError::Value("unsafe_chat_sandbox".into())
}

fn path_text(path: &Path) -> String {
    path.to_string_lossy().to_string()
}

/// `Path.is_symlink()` (errors other than "not there" propagate).
fn is_symlink(path: &Path) -> Result<bool, ChatError> {
    match std::fs::symlink_metadata(path) {
        Ok(info) => Ok(info.file_type().is_symlink()),
        Err(e) if matches!(e.raw_os_error(), Some(libc::ENOENT) | Some(libc::ENOTDIR) | Some(libc::EBADF) | Some(libc::ELOOP)) => Ok(false),
        Err(e) => Err(os(e)),
    }
}

/// A real directory at exactly this path (no symlink anywhere in it), or an error.
fn real_dir(path: &Path) -> Result<(), ChatError> {
    let info = std::fs::symlink_metadata(path).map_err(os)?;
    if !info.is_dir() || py_realpath(&path_text(path)) != path_text(path) {
        return Err(unsafe_sandbox());
    }
    Ok(())
}

/// D10 (security review L2, stricter than Python): a descriptor on the directory at exactly
/// `path`, opened component by component from `/` without following any link (so it succeeds
/// only where [`real_dir`] does). Later operations go through it with `*at` calls, so a command
/// still running that renames `build/` or swaps it for a symlink after the check cannot redirect
/// them (Python checks `realpath` and then opens `inputs / name` by path).
fn dir_fd(path: &Path) -> Result<OwnedFd, ChatError> {
    let flags = OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC;
    if !path.is_absolute() {
        return Err(unsafe_sandbox());
    }
    let mut current = rustix::fs::open("/", flags, Mode::empty()).map_err(|e| os(std::io::Error::from(e)))?;
    for component in path.components() {
        match component {
            std::path::Component::RootDir => {}
            std::path::Component::Normal(name) => {
                current = rustix::fs::openat(&current, name, flags, Mode::empty()).map_err(|_| unsafe_sandbox())?;
            }
            _ => return Err(unsafe_sandbox()),
        }
    }
    Ok(current)
}

/// `Path.mkdir(mode, parents=True, exist_ok=True)`: parents with the default mode.
fn mkdir_parents(path: &Path, mode: u32) -> Result<(), ChatError> {
    use std::os::unix::fs::DirBuilderExt;
    match std::fs::DirBuilder::new().mode(mode).create(path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
                mkdir_parents(parent, 0o777)?;
            }
            match std::fs::DirBuilder::new().mode(mode).create(path) {
                Err(e) if !(e.kind() == std::io::ErrorKind::AlreadyExists && path.is_dir()) => Err(os(e)),
                _ => Ok(()),
            }
        }
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists && path.is_dir() => Ok(()),
        Err(e) => Err(os(e)),
    }
}

/// The folder of build/ holding a copy of the program delivered in the chat.
pub const DELIVERED_DIR: &str = "progetto";
const DELIVERED_MAX_FILES: usize = 40;
const DELIVERED_MAX_BYTES: u64 = 16 * 1024 * 1024;

/// The source files of a delivered project, relative and sorted: regular files only, never
/// through a link, without dot entries and host folders (`build`, `target`, `node_modules`).
pub fn delivered_sources(root: &Path) -> Vec<String> {
    list_sources(root, None)
}

/// Find at most two matches: unlike the chat summary, earlier unrelated files
/// must not hide a second match. A path is relative to the project root.
pub(crate) fn named_sources(root: &Path, name: &str) -> Vec<String> {
    list_sources(root, Some(name))
}

/// The chat preview is bounded. An explicitly requested source archive must be
/// complete or fail, including empty files and source modules below preview depth.
pub(crate) fn archive_sources(root: &Path) -> Option<Vec<String>> {
    let mut directories = vec![std::path::PathBuf::new()];
    let mut files = Vec::new();
    while let Some(dir) = directories.pop() {
        for entry in std::fs::read_dir(root.join(&dir)).ok()? {
            let entry = entry.ok()?;
            let name = entry.file_name();
            let piece = name.to_str()?;
            if earendel_sandbox::paths::restricted_piece(piece) || piece.ends_with(".pyc") { continue; }
            // The archive this makes, left at the top by an earlier hand-over or job: never a zip
            // inside the zip (walk 2026-12-08, C2).
            if dir.as_os_str().is_empty() && earendel_i18n::is_project_archive(piece) { continue; }
            let relative = dir.join(name);
            let kind = entry.file_type().ok()?;
            if kind.is_dir() {
                directories.push(relative);
            } else if kind.is_file() {
                // ZipWriter emits classic ZIP with a 16-bit count.
                if files.len() == u16::MAX as usize { return None; }
                files.push(relative.into_os_string().into_string().ok()?);
            }
        }
    }
    files.sort();
    Some(files)
}

fn list_sources(root: &Path, wanted: Option<&str>) -> Vec<String> {
    fn walk(root: &Path, relative: &Path, depth: usize, found: &mut Vec<String>, wanted: Option<&str>) {
        let limit = if wanted.is_some() { 2 } else { DELIVERED_MAX_FILES };
        let exact = wanted.filter(|name| name.contains('/')).map(|name| Path::new(name.strip_prefix("./").unwrap_or(name)));
        let Ok(entries) = std::fs::read_dir(root.join(relative)) else { return };
        let mut entries: Vec<_> = entries.flatten().collect();
        entries.sort_by_key(|e| e.file_name());
        for entry in entries {
            if found.len() >= limit { break; }
            let name = entry.file_name();
            let text = name.to_string_lossy();
            // Compiled caches are not sources (owui-native live test 2026-10-30: the router was told
            // the program is `progetto/__pycache__/leggi_dati.cpython-315.pyc`).
            let cache = text == "__pycache__" || text.ends_with(".pyc");
            if text.starts_with('.') || cache || ["build", "target", "node_modules"].contains(&text.as_ref()) {
                continue;
            }
            let Ok(kind) = entry.file_type() else { continue };
            let path = relative.join(&name);
            if kind.is_file() && wanted.is_none_or(|name| exact.map_or(text == name, |target| target == path)) {
                found.push(path.to_string_lossy().into_owned());
            } else if kind.is_dir() && exact.map_or(wanted.is_some() || depth < 4, |target| target.starts_with(&path)) {
                walk(root, &path, depth + 1, found, wanted);
            }
        }
    }
    let mut found = Vec::new();
    walk(root, Path::new(""), 0, &mut found, wanted);
    found
}

/// Every regular file under `dir` (links not followed, at most [`COPY_DIGESTS_MAX`]) with its SHA-256,
/// by its path under `prefix/`.
pub fn file_digests(dir: &Path, prefix: &str) -> std::collections::BTreeMap<String, String> {
    use sha2::{Digest, Sha256};
    fn walk(dir: &Path, rel: &str, depth: usize, out: &mut std::collections::BTreeMap<String, String>) {
        let Ok(items) = std::fs::read_dir(dir) else { return };
        for item in items.flatten() {
            if out.len() >= COPY_DIGESTS_MAX {
                return;
            }
            let Ok(kind) = item.file_type() else { continue };
            let name = format!("{rel}/{}", item.file_name().to_string_lossy());
            if kind.is_dir() && depth < 8 {
                walk(&item.path(), &name, depth + 1, out);
            } else if kind.is_file() {
                if let Ok(bytes) = std::fs::read(item.path()) {
                    out.insert(name, format!("{:x}", Sha256::digest(&bytes)));
                }
            }
        }
    }
    let mut out = std::collections::BTreeMap::new();
    walk(dir, prefix, 0, &mut out);
    out
}

/// At most this many files are compared before and after a chat command.
pub const COPY_DIGESTS_MAX: usize = 2000;

/// The copies a command changed or removed (`before` → `after`, [`file_digests`]); new files are its
/// outputs, not changes.
pub fn changed_copies(before: &std::collections::BTreeMap<String, String>, after: &std::collections::BTreeMap<String, String>) -> Vec<String> {
    before.iter().filter(|(path, digest)| after.get(*path) != Some(*digest)).map(|(path, _)| path.clone()).collect()
}

/// Per-chat folder: inputs in build/in, outputs in build/out, commands run in build/.
pub struct ChatSandbox<W> {
    pub workspace: W,
    pub inputs: PathBuf,
    pub outputs: PathBuf,
    /// The chat whose commands run here: a command waiting for the person's yes names it, so the
    /// app shows the card on that chat.
    pub chat: String,
}

impl<W: CommandWorkspace> ChatSandbox<W> {
    /// `ChatSandbox(root)`; `open_workspace(root)` is `Workspace(root)`.
    pub fn open(root: &str, open_workspace: impl FnOnce(&str) -> Result<W, ChatError>) -> Result<Self, ChatError> {
        let root_text = crate::chat_agent::support::py_path(root);
        let root = PathBuf::from(&root_text);
        let parent = match root.parent() {
            Some(p) if !p.as_os_str().is_empty() => p.to_path_buf(),
            Some(_) => PathBuf::from("."),
            None => root.clone(),
        };
        if is_symlink(&root)? || is_symlink(&parent)? {
            return Err(unsafe_sandbox());
        }
        mkdir_parents(&root, 0o700)?;
        let workspace = open_workspace(&root_text)?;
        let base = workspace.root()?;
        let sandbox = ChatSandbox { inputs: base.join("build").join("in"), outputs: base.join("build").join("out"), workspace, chat: String::new() };
        sandbox.reset()?;
        Ok(sandbox)
    }

    /// The sandbox of a workspace that already exists (the bridge keeps the Python object).
    pub fn from_parts(workspace: W, inputs: PathBuf, outputs: PathBuf) -> Self {
        ChatSandbox { workspace, inputs, outputs, chat: String::new() }
    }

    /// Fresh in/ and out/ before every run. A previous command may have replaced them with a
    /// symlink or a file (it can write in build/); remove that, never follow it.
    pub fn reset(&self) -> Result<(), ChatError> {
        let build = self.inputs.parent().map(Path::to_path_buf).unwrap_or_default();
        real_dir(&build)?;
        // D10 (L2): removed and recreated through a no-follow descriptor on the folder's parent.
        let errno = |e: rustix::io::Errno| os(std::io::Error::from(e));
        for folder in [&self.inputs, &self.outputs, &self.delivered()] {
            let parent = dir_fd(folder.parent().unwrap_or(Path::new("/")))?;
            let name = folder.file_name().ok_or_else(unsafe_sandbox)?;
            if let Ok(info) = rustix::fs::statat(&parent, name, AtFlags::SYMLINK_NOFOLLOW) {
                if FileType::from_raw_mode(info.st_mode as _) == FileType::Directory {
                    earendel_sandbox::files::remove_tree_at(std::os::fd::AsFd::as_fd(&parent), name).map_err(errno)?;
                } else {
                    rustix::fs::unlinkat(&parent, name, AtFlags::empty()).map_err(errno)?;
                }
            }
            rustix::fs::mkdirat(&parent, name, Mode::from_raw_mode(0o700)).map_err(errno)?;
            real_dir(folder)?;
        }
        Ok(())
    }

    /// The copies of the person's files a command may change: attachments in `in/`, the delivered
    /// program in `progetto/` ([`file_digests`]).
    pub fn copies(&self) -> std::collections::BTreeMap<String, String> {
        let mut all = file_digests(&self.inputs, "in");
        all.extend(file_digests(&self.delivered(), DELIVERED_DIR));
        all
    }

    fn delivered(&self) -> PathBuf {
        self.inputs.parent().map(Path::to_path_buf).unwrap_or_default().join(DELIVERED_DIR)
    }

    /// Copy the delivered program's `files` from `project` into build/progetto/: regular files with
    /// one link, read without following a link, written through no-follow descriptors like the inputs.
    pub fn add_delivered(&self, project: &Path, files: &[String]) -> Result<Vec<String>, ChatError> {
        let errno = |e: rustix::io::Errno| os(std::io::Error::from(e));
        let read_flags = OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::CLOEXEC;
        let dir_flags = OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC;
        let source_root = dir_fd(project)?;
        let target_root = dir_fd(&self.delivered())?;
        let (mut copied, mut total) = (Vec::new(), 0u64);
        for relative in files.iter().take(DELIVERED_MAX_FILES) {
            let parts: Vec<&str> = relative.split('/').collect();
            if parts.iter().any(|p| p.is_empty() || p.starts_with('.')) {
                continue;
            }
            let (name, folders) = parts.split_last().expect("split of a non-empty path");
            let (mut source, mut target) = (rustix::io::dup(&source_root).map_err(errno)?, rustix::io::dup(&target_root).map_err(errno)?);
            let mut ok = true;
            for folder in folders {
                let Ok(next) = rustix::fs::openat(&source, *folder, dir_flags, Mode::empty()) else { ok = false; break };
                source = next;
                match rustix::fs::mkdirat(&target, *folder, Mode::from_raw_mode(0o700)) {
                    Ok(()) | Err(rustix::io::Errno::EXIST) => {}
                    Err(e) => return Err(errno(e)),
                }
                target = rustix::fs::openat(&target, *folder, dir_flags, Mode::empty()).map_err(|_| unsafe_sandbox())?;
            }
            let Some(handle) = ok.then(|| rustix::fs::openat(&source, *name, read_flags, Mode::empty()).ok()).flatten() else { continue };
            let info = rustix::fs::fstat(&handle).map_err(errno)?;
            // One link only, as for out/: a hard link in the project would copy a file from outside it.
            if FileType::from_raw_mode(info.st_mode as _) != FileType::RegularFile
                || info.st_nlink != 1
                || total + info.st_size as u64 > DELIVERED_MAX_BYTES
            {
                continue;
            }
            let mut data = Vec::new();
            std::fs::File::from(handle).read_to_end(&mut data).map_err(os)?;
            total += data.len() as u64;
            let flags = OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL | OFlags::NOFOLLOW | OFlags::CLOEXEC;
            let out = rustix::fs::openat(&target, *name, flags, Mode::from_raw_mode(0o600)).map_err(errno)?;
            std::io::Write::write_all(&mut std::fs::File::from(out), &data).map_err(os)?;
            copied.push(format!("{DELIVERED_DIR}/{relative}"));
        }
        Ok(copied)
    }

    pub fn add_input(&self, sandbox_name: &str, data: &[u8]) -> Result<String, ChatError> {
        if safe_name(&Value::String(sandbox_name.into()), &[]) != sandbox_name {
            return Err(ChatError::Value("unsafe_input_name".into()));
        }
        real_dir(&self.inputs)?;
        // D10 (L2): created through a no-follow descriptor on in/, never by path.
        let inputs = dir_fd(&self.inputs)?;
        let flags = OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL | OFlags::NOFOLLOW | OFlags::CLOEXEC;
        let handle = rustix::fs::openat(&inputs, sandbox_name, flags, Mode::from_raw_mode(0o600)).map_err(|e| os(std::io::Error::from(e)))?;
        let mut out = std::fs::File::from(handle);
        std::io::Write::write_all(&mut out, data).map_err(os)?;
        Ok(format!("in/{sandbox_name}"))
    }

    /// [(safe name, bytes)] of the regular files the command left in out/.
    ///
    /// Model-run code could leave symlinks or hard links to files outside the chat folder; the
    /// host is not sandboxed, so every file is opened without following links, through a handle
    /// on out/ itself, and must be a regular file with one link and within the size limit.
    pub fn read_outputs(&self, limits: Limits) -> Result<Vec<(String, Vec<u8>)>, ChatError> {
        read_outputs(&self.outputs, limits)
    }

    /// Install `package` for this chat's commands ([`CommandWorkspace::install`]).
    pub fn install(&self, package: &str, cancel: Option<&W::Cancel>, timeout: f64) -> Result<Value, ChatError> {
        self.workspace.install(package, cancel, timeout)
    }

    /// `await sandbox.run(command, cancel_event, timeout)`.
    pub fn run(&self, command: &str, cancel: Option<&W::Cancel>, timeout: f64, limits: Limits) -> Result<(Value, Outputs), ChatError> {
        let Ok(argv) = pycompat::shlex::split(command, false) else {
            return Ok((json!({"ok": false, "reason": "invalid_command", "exit_code": null, "stdout": "", "stderr": ""}), Vec::new()));
        };
        // Impostazioni › Sicurezza › Approvazione dei comandi: a no runs nothing.
        if let Some(gate) = earendel_job::command_approval::installed() {
            let wait = crate::arc_settings::ArcSettings::current().approval_minutes as f64 * 60.0;
            if !earendel_job::command_approval::approved_blocking(gate, &argv, "chat", &self.chat, wait, &|| false) {
                let detail = earendel_i18n::tr(earendel_job::command_approval::DENIED_DETAIL);
                return Ok((json!({"ok": false, "reason": earendel_job::command_approval::DENIED, "detail": detail, "exit_code": null, "stdout": "", "stderr": ""}), Vec::new()));
            }
        }
        let result = self.workspace.run_command(&argv, cancel, timeout, "build", limits.max_file)?;
        let outputs = if earendel_core::py::truthy(earendel_core::py::get(&result, "ok")) { self.read_outputs(limits)? } else { Vec::new() };
        Ok((result, outputs))
    }
}

/// A directory entry's name as Python's `os.listdir` gives it (UTF-8 with surrogateescape):
/// code points for sorting, and a text with one U+FFFD per undecodable byte for `safe_name`
/// (which replaces it like the surrogate it stands for).
fn entry_name(raw: &[u8]) -> (Vec<u32>, String) {
    let mut units = Vec::new();
    let mut text = String::new();
    let mut rest = raw;
    while !rest.is_empty() {
        match std::str::from_utf8(rest) {
            Ok(valid) => {
                units.extend(valid.chars().map(|c| c as u32));
                text.push_str(valid);
                break;
            }
            Err(e) => {
                let (valid, bad) = rest.split_at(e.valid_up_to());
                let valid = std::str::from_utf8(valid).unwrap_or("");
                units.extend(valid.chars().map(|c| c as u32));
                text.push_str(valid);
                let skip = e.error_len().unwrap_or(bad.len());
                for &b in &bad[..skip] {
                    units.push(0xdc00 + b as u32);
                    text.push('\u{fffd}');
                }
                rest = &bad[skip..];
            }
        }
    }
    (units, text)
}

/// `ChatSandbox.read_outputs` on the folder `outputs`.
pub fn read_outputs(outputs: &Path, limits: Limits) -> Result<Vec<(String, Vec<u8>)>, ChatError> {
    let Ok(folder): Result<OwnedFd, _> =
        rustix::fs::open(outputs, OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC, Mode::empty())
    else {
        return Ok(Vec::new());
    };
    if py_realpath(&path_text(outputs)) != path_text(outputs) {
        return Ok(Vec::new());
    }
    let mut entries: Vec<(Vec<u32>, String, Vec<u8>)> = Vec::new();
    for entry in rustix::fs::Dir::read_from(&folder).map_err(os)? {
        let entry = entry.map_err(os)?;
        let raw = entry.file_name().to_bytes().to_vec();
        if raw == b"." || raw == b".." {
            continue;
        }
        let (units, text) = entry_name(&raw);
        entries.push((units, text, raw));
    }
    entries.sort_by(|a, b| a.0.cmp(&b.0));
    let (mut found, mut taken, mut total): (Outputs, Vec<String>, u64) = (Vec::new(), Vec::new(), 0);
    for (_, text, raw) in entries {
        if found.len() >= limits.max_outputs {
            break;
        }
        let name = std::ffi::OsStr::from_bytes(&raw);
        // Never open a FIFO or device: opening one could block the host forever.
        match rustix::fs::statat(&folder, name, AtFlags::SYMLINK_NOFOLLOW) {
            Ok(info) if FileType::from_raw_mode(info.st_mode) == FileType::RegularFile => {}
            _ => continue,
        }
        let Ok(handle) = rustix::fs::openat(&folder, name, OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC, Mode::empty())
        else {
            continue;
        };
        let info = rustix::fs::fstat(&handle).map_err(os)?;
        let size = info.st_size.max(0) as u64;
        if FileType::from_raw_mode(info.st_mode) != FileType::RegularFile
            || info.st_nlink != 1
            || size > limits.max_file
            || total + size > limits.max_total
        {
            continue;
        }
        let mut data = Vec::new();
        std::fs::File::from(handle).take(limits.max_file + 1).read_to_end(&mut data).map_err(os)?;
        let length = data.len() as u64;
        if length > limits.max_file || total + length > limits.max_total {
            continue;
        }
        total += length;
        let safe = safe_name(&Value::String(text), &taken);
        taken.push(safe.clone());
        found.push((safe, data));
    }
    Ok(found)
}
