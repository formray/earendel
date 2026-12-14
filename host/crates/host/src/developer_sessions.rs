//! Port of `scripts/developer_sessions.py`: native-authorized project copies and owned frontend
//! preview lifecycle.
//!
//! The private native key never enters the chat page or a generated preview.
//! Account authentication is performed by the existing local host before this
//! controller accepts a selected folder. Model plans cannot select external roots.
//!
//! Layout:
//! - [`ProjectSessions`]: the controller (`class ProjectSessions`), on the Rust
//!   [`earendel_sandbox::Workspace`], the copied-data store of `earendel_data` and
//!   [`crate::developer_projects::import_project`].
//! - [`Resources`]: the owned preview and API (`developer_preview.FrontendPreview`,
//!   `developer_api.OwnedAPI`). Their Rust ports land separately; until then the controller
//!   reaches them through this trait (the bridge implements it with the Python classes).
//! - [`handle_control`]: the `/earendel/projects` routes, over the [`ControlLoop`] (the task
//!   module's request context) and a [`Controller`] (`sessions()`).
//!
//! Python's `threading.RLock` becomes one `Mutex` around the controller state; the internal
//! helpers that Python calls with the lock held take the locked state instead of re-locking.

use crate::developer_projects::{self, ImportError, Limits, Probes};
use earendel_core::developer_context::pyobj;
use earendel_sandbox::{HostConfig, Workspace};
use serde_json::{json, Map, Value};
use std::ffi::CString;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, OnceLock};

pub mod chat_projects;
pub mod control;
pub mod native;
pub mod paths;
#[cfg(test)]
mod tests;

pub use control::{handle_control, ControlLoop, Controller, Outcome};
pub use native::NativeResources;

// ---------------------------------------------------------------------------------------------
// Exceptions

/// A Python exception as the callers' `except` clauses see it: its classes (most derived first,
/// `BaseException` last), `str(error)`, and — for one raised by a Python collaborator in the
/// bridge — the id under which the original object waits to be raised again unchanged.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessError {
    pub kinds: Vec<String>,
    pub message: String,
    pub python: Option<u64>,
}

pub type Res<T> = Result<T, SessError>;

fn chain(kind: &str) -> &'static [&'static str] {
    match kind {
        "ProjectSessionError" | "DataError" | "WorkspaceError" | "ProjectImportError" | "JSONDecodeError" => {
            &["ValueError", "Exception", "BaseException"]
        }
        "OwnedAPIError" | "PreviewError" => &["WorkspaceError", "ValueError", "Exception", "BaseException"],
        "UnicodeEncodeError" | "UnicodeDecodeError" => &["UnicodeError", "ValueError", "Exception", "BaseException"],
        "ValueError" | "OSError" | "TypeError" | "AttributeError" | "RuntimeError" => &["Exception", "BaseException"],
        "KeyError" | "IndexError" => &["LookupError", "Exception", "BaseException"],
        "RecursionError" => &["RuntimeError", "Exception", "BaseException"],
        "TimeoutExpired" => &["SubprocessError", "Exception", "BaseException"],
        "ConnectionRefusedError" | "ConnectionResetError" | "ConnectionAbortedError" | "BrokenPipeError" => {
            &["ConnectionError", "OSError", "Exception", "BaseException"]
        }
        "CancelledError" => &["BaseException"],
        k if k.ends_with("Error") && OS_KINDS.contains(&k) => &["OSError", "Exception", "BaseException"],
        _ => &["Exception", "BaseException"],
    }
}

const OS_KINDS: &[&str] = &[
    "FileNotFoundError",
    "FileExistsError",
    "PermissionError",
    "NotADirectoryError",
    "IsADirectoryError",
    "BlockingIOError",
    "InterruptedError",
    "ChildProcessError",
    "ProcessLookupError",
    "TimeoutError",
];

impl SessError {
    pub fn new(kind: &str, message: impl Into<String>) -> SessError {
        let mut kinds = vec![kind.to_string()];
        kinds.extend(chain(kind).iter().map(|k| k.to_string()));
        SessError { kinds, message: message.into(), python: None }
    }
    /// `ProjectSessionError(reason)`
    pub fn session(reason: &str) -> SessError {
        SessError::new("ProjectSessionError", reason)
    }
    /// `developer_data.DataError(reason)`
    pub fn data(reason: &str) -> SessError {
        SessError::new("DataError", reason)
    }
    /// `OSError(errno, strerror)` as its errno subclass.
    pub fn os(errno: i32) -> SessError {
        let kind = match errno {
            libc::ENOENT => "FileNotFoundError",
            libc::EEXIST => "FileExistsError",
            libc::EACCES | libc::EPERM => "PermissionError",
            libc::ENOTDIR => "NotADirectoryError",
            libc::EISDIR => "IsADirectoryError",
            libc::EAGAIN | libc::EALREADY | libc::EINPROGRESS => "BlockingIOError",
            libc::EINTR => "InterruptedError",
            libc::ECHILD => "ChildProcessError",
            libc::ESRCH => "ProcessLookupError",
            libc::ETIMEDOUT => "TimeoutError",
            libc::EPIPE | libc::ESHUTDOWN => "BrokenPipeError",
            libc::ECONNABORTED => "ConnectionAbortedError",
            libc::ECONNREFUSED => "ConnectionRefusedError",
            libc::ECONNRESET => "ConnectionResetError",
            _ => "OSError",
        };
        let text = std::io::Error::from_raw_os_error(errno).to_string();
        let text = text.split(" (os error").next().unwrap_or("").to_string();
        SessError::new(kind, format!("[Errno {errno}] {text}"))
    }
    pub fn last_os() -> SessError {
        SessError::os(std::io::Error::last_os_error().raw_os_error().unwrap_or(libc::EIO))
    }
    pub fn kind(&self) -> &str {
        self.kinds.first().map(String::as_str).unwrap_or("Exception")
    }
    /// `isinstance(error, kind)`.
    pub fn is(&self, kind: &str) -> bool {
        self.kinds.iter().any(|k| k == kind)
    }
}

impl From<earendel_sandbox::workspace::Error> for SessError {
    fn from(error: earendel_sandbox::workspace::Error) -> SessError {
        use earendel_sandbox::workspace::Error as E;
        match error {
            E::Workspace(e) => SessError::new("WorkspaceError", e.code()),
            E::Os(errno) => SessError::os(errno),
            E::Data(code) => SessError::data(&code),
            E::Value => SessError::new("ValueError", "embedded null byte"),
            E::Timeout => SessError::new("TimeoutExpired", ""),
            E::Aborted => SessError::new("CancelledError", ""),
        }
    }
}

fn import_error(error: ImportError) -> SessError {
    match error {
        ImportError::Reason(reason) => SessError::new("ProjectImportError", reason),
        ImportError::Os(errno) => SessError::os(errno),
        ImportError::Other(e) => SessError { kinds: e.mro.clone(), message: e.message.clone(), python: None },
    }
}

fn data_error(error: earendel_data::DataError) -> SessError {
    SessError::data(error.0)
}

// ---------------------------------------------------------------------------------------------
// Values (Python objects as tagged JSON, earendel_core::developer_context::pyobj)

/// `isinstance(v, str)` and its text when it is valid Unicode (`None` for a lone surrogate).
fn plain_str(v: &Value) -> Option<&str> {
    v.as_str()
}

fn is_str(v: &Value) -> bool {
    pyobj::py_str(v).is_some()
}

/// `dict.get(key)` on a dict in either form (plain, or tagged pairs).
pub fn dict_get<'a>(v: &'a Value, key: &str) -> Option<&'a Value> {
    match pyobj::kind(v) {
        None => v.as_object()?.get(key),
        Some("dict") => v["items"].as_array()?.iter().rev().find(|pair| pair[0].as_str() == Some(key)).map(|pair| &pair[1]),
        _ => None,
    }
}

/// `set(d) == {keys}` for a dict in either form.
/// Every key of `keys` and only keys of `keys` or `optional`.
pub fn keys_within(v: &Value, keys: &[&str], optional: &[&str]) -> bool {
    match pyobj::kind(v) {
        None => v.as_object().is_some_and(|m| keys.iter().all(|k| m.contains_key(*k)) && m.keys().all(|k| keys.contains(&k.as_str()) || optional.contains(&k.as_str()))),
        _ => false,
    }
}

pub fn keys_are(v: &Value, keys: &[&str]) -> bool {
    match pyobj::kind(v) {
        None => v.as_object().is_some_and(|m| m.len() == keys.len() && keys.iter().all(|k| m.contains_key(*k))),
        _ => false,
    }
}

fn sha256_hex(data: &[u8]) -> String {
    pycompat::text::sha256_hex(data)
}

/// `secrets.token_hex(32)`. Fails closed like Python's `secrets` (which raises): a key is never
/// written from a failed or partial read of the system's random source (automated review).
fn token_hex() -> Res<String> {
    let mut bytes = [0u8; 32];
    // SAFETY: getentropy fills at most 256 bytes of a buffer we own; 32 here.
    if unsafe { libc::getentropy(bytes.as_mut_ptr().cast(), bytes.len()) } != 0 || bytes.iter().all(|b| *b == 0) {
        return Err(SessError::session("unsafe_native_access"));
    }
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

/// Whether anything (even a link) is at `path`, without following it.
fn paths_exists(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok()
}

fn cstring(path: &Path) -> Res<CString> {
    use std::os::unix::ffi::OsStrExt;
    CString::new(path.as_os_str().as_bytes()).map_err(|_| SessError::new("ValueError", "embedded null byte"))
}

/// An open descriptor, closed on drop.
struct Fd(i32);

impl Drop for Fd {
    fn drop(&mut self) {
        // SAFETY: closing a descriptor this struct owns, once.
        unsafe { libc::close(self.0) };
    }
}

fn open(path: &Path, flags: i32, mode: libc::c_uint) -> Res<Fd> {
    let c = cstring(path)?;
    // SAFETY: open with a NUL-terminated path; the descriptor is owned by Fd.
    let fd = unsafe { libc::open(c.as_ptr(), flags | libc::O_CLOEXEC, mode) };
    if fd < 0 {
        return Err(SessError::last_os());
    }
    Ok(Fd(fd))
}

fn fstat(fd: i32) -> Res<libc::stat> {
    // SAFETY: fstat into a zeroed stat we own.
    let mut info: libc::stat = unsafe { std::mem::zeroed() };
    if unsafe { libc::fstat(fd, &mut info) } != 0 {
        return Err(SessError::last_os());
    }
    Ok(info)
}

/// `stream.read(n)` on a buffered binary file: read until `n` bytes or end of file.
fn read_up_to(fd: i32, n: usize) -> Res<Vec<u8>> {
    let mut out = vec![0u8; n];
    let mut got = 0;
    while got < n {
        // SAFETY: read into the unfilled tail of a buffer we own.
        let count = unsafe { libc::read(fd, out[got..].as_mut_ptr().cast(), n - got) };
        if count < 0 {
            let error = std::io::Error::last_os_error();
            if error.raw_os_error() == Some(libc::EINTR) {
                continue;
            }
            return Err(SessError::os(error.raw_os_error().unwrap_or(libc::EIO)));
        }
        if count == 0 {
            break;
        }
        got += count as usize;
    }
    out.truncate(got);
    Ok(out)
}

fn write_all(fd: i32, mut data: &[u8]) -> Res<()> {
    while !data.is_empty() {
        // SAFETY: write from a borrowed slice.
        let count = unsafe { libc::write(fd, data.as_ptr().cast(), data.len()) };
        if count < 0 {
            let error = std::io::Error::last_os_error();
            if error.raw_os_error() == Some(libc::EINTR) {
                continue;
            }
            return Err(SessError::os(error.raw_os_error().unwrap_or(libc::EIO)));
        }
        data = &data[count as usize..];
    }
    Ok(())
}

fn getuid() -> u32 {
    // SAFETY: getuid has no preconditions.
    unsafe { libc::getuid() }
}

// ---------------------------------------------------------------------------------------------
// Module functions

/// `_safe_directory(path)`
pub fn safe_directory(path: &Path) -> Res<PathBuf> {
    let path = paths::absolute(path);
    for parent in paths::with_parents(&path) {
        if paths::is_symlink(&parent)? {
            return Err(SessError::session("unsafe_project_directory"));
        }
    }
    paths::mkdir_parents(&path, 0o700)?;
    if !paths::is_dir(&path)? || paths::stat(&path)?.st_uid != getuid() {
        return Err(SessError::session("unsafe_project_directory"));
    }
    Ok(path)
}

/// `_private_json(path, value)`: `json.dumps(value, ensure_ascii=False)`, a new 0600 file.
pub fn private_json(path: &Path, value: &Value) -> Res<()> {
    let payload = pycompat::json::Dumps::new().ascii(false).dumps(value);
    let fd = open(path, libc::O_WRONLY | libc::O_CREAT | libc::O_EXCL | libc::O_NOFOLLOW, 0o600)?;
    write_all(fd.0, payload.as_bytes())
}

// ---------------------------------------------------------------------------------------------
// The owned preview and API

/// The owned resources of one preview session, as the controller keeps them. Each id names an
/// object of the [`Resources`] implementation (in the bridge: a Python object reference).
pub type ResourceId = Value;

/// `developer_preview.FrontendPreview` and `developer_api.OwnedAPI`, as `start_preview` and the
/// stop methods use them. Errors are the resources' own exceptions.
pub trait Resources {
    /// The workspace object both resources of one start share (`Workspace(root)`).
    fn open(&self, root: &Path) -> Res<ResourceId>;
    /// `OwnedAPI(workspace)`
    fn new_api(&self, workspace: &ResourceId) -> Res<ResourceId>;
    /// `api.start()`: the loopback lease the preview proxies to.
    fn start_api(&self, api: &ResourceId) -> Res<ResourceId>;
    /// `FrontendPreview(workspace, api=lease)`
    fn new_preview(&self, workspace: &ResourceId, lease: Option<&ResourceId>) -> Res<ResourceId>;
    /// `preview.start()`: `{'url': ..., 'source_fingerprint': ...}`.
    fn start_preview(&self, preview: &ResourceId) -> Res<Map<String, Value>>;
    /// `resource.stop()`
    fn stop(&self, resource: &ResourceId) -> Res<()>;
}

/// Refuses every start: a host without the preview port yet.
pub struct NoResources;

impl Resources for NoResources {
    fn open(&self, _: &Path) -> Res<ResourceId> {
        Err(SessError::new("PreviewError", "preview_unavailable"))
    }
    fn new_api(&self, _: &ResourceId) -> Res<ResourceId> {
        Err(SessError::new("OwnedAPIError", "api_unavailable"))
    }
    fn start_api(&self, _: &ResourceId) -> Res<ResourceId> {
        Err(SessError::new("OwnedAPIError", "api_unavailable"))
    }
    fn new_preview(&self, _: &ResourceId, _: Option<&ResourceId>) -> Res<ResourceId> {
        Err(SessError::new("PreviewError", "preview_unavailable"))
    }
    fn start_preview(&self, _: &ResourceId) -> Res<Map<String, Value>> {
        Err(SessError::new("PreviewError", "preview_unavailable"))
    }
    fn stop(&self, _: &ResourceId) -> Res<()> {
        Ok(())
    }
}

// ---------------------------------------------------------------------------------------------
// The controller

/// One `_previews` entry: `(owned_root, preview, api)`.
#[derive(Debug, Clone, PartialEq)]
pub struct Owned {
    pub root: String,
    pub preview: Option<ResourceId>,
    pub api: Option<ResourceId>,
}

/// `_previews`: `{(user, window): (root, preview, api)}` in insertion order.
#[derive(Debug, Default)]
pub struct State {
    pub previews: Vec<((String, String), Owned)>,
}

impl State {
    fn position(&self, key: &(String, String)) -> Option<usize> {
        self.previews.iter().position(|(k, _)| k == key)
    }
    /// `self._previews[key] = value` (an existing key keeps its place).
    pub fn set(&mut self, key: (String, String), value: Owned) {
        match self.position(&key) {
            Some(at) => self.previews[at].1 = value,
            None => self.previews.push((key, value)),
        }
    }
    fn delete(&mut self, key: &(String, String)) {
        if let Some(at) = self.position(key) {
            self.previews.remove(at);
        }
    }
}

pub struct ProjectSessions {
    /// `Path(base).absolute()`
    pub base: PathBuf,
    /// `Path(key_path).absolute()`
    pub key_path: PathBuf,
    /// What `Workspace(root)` takes from the host process (`sys.executable`, support files).
    pub host: HostConfig,
    /// The `earendel-migrate` runner the copied-data store hands to migration stages.
    pub runner: PathBuf,
    /// `self._key` (read without the controller lock, as Python's `authorize` does).
    key: Mutex<Option<Vec<u8>>>,
    state: Mutex<State>,
    /// The new chat's jobs, for its projects (`chat/<name>`, 1.18.0); tests give their own.
    pub(crate) chat: chat_projects::Source,
    /// What the Python tests reach with `patch.object(Workspace, ...)` (unit tests only).
    #[cfg(test)]
    pub(crate) hooks: Mutex<TestHooks>,
}

/// Test doubles for `Workspace.import_copied_data` (a check before it) and `Workspace._atomic`
/// (an injected `OSError`).
#[cfg(test)]
#[derive(Default)]
pub(crate) struct TestHooks {
    pub before_import: Option<Box<dyn Fn() + Send>>,
    pub atomic_fails: bool,
}

/// A user id as the Python code receives it: `str` values for the sha256 and the key tuple.
fn text(v: &Value) -> String {
    match pyobj::py_str(v) {
        Some(s) => s.lossy(),
        None => pyobj::repr(v),
    }
}

/// `hashlib.sha256(user.encode()).hexdigest()`; `str.encode` refuses a lone surrogate.
fn owner_hash(user: &Value) -> Res<String> {
    match user {
        Value::String(s) => Ok(sha256_hex(s.as_bytes())),
        _ if is_str(user) => Err(SessError::new("UnicodeEncodeError", "'utf-8' codec can't encode character: surrogates not allowed")),
        _ => Err(SessError::new("AttributeError", format!("'{}' object has no attribute 'encode'", pyobj::type_name(user)))),
    }
}

fn fullmatch(pattern: &'static pycompat::re::Re, v: &Value) -> bool {
    plain_str(v).is_some_and(|s| pattern.fullmatch(s).is_some())
}

/// What kind of project the copy is, from its file names, so the window suggests a request that
/// fits it (final27c: a Python project was told to change "il frontend o il backend Node").
/// One of "web" (pages, maybe a Node backend), "node", "python", "rust", "other".
pub fn project_kind<'a>(paths: impl IntoIterator<Item = &'a str>) -> &'static str {
    let paths: Vec<&str> = paths.into_iter().collect();
    let name = |p: &&str| p.rsplit('/').next().unwrap_or(p).to_ascii_lowercase();
    let ends = |exts: &[&str]| paths.iter().any(|p| exts.iter().any(|e| name(p).ends_with(e)));
    let named = |files: &[&str]| paths.iter().any(|p| files.contains(&name(p).as_str()));
    if named(&["cargo.toml"]) {
        "rust"
    } else if ends(&[".html", ".htm"]) {
        "web"
    } else if named(&["package.json"]) || ends(&[".mjs", ".cjs", ".js", ".ts", ".jsx", ".tsx"]) {
        "node"
    } else if named(&["pyproject.toml", "requirements.txt"]) || ends(&[".py"]) {
        "python"
    } else if ends(&[".rs"]) {
        "rust"
    } else {
        "other"
    }
}

/// A project folder an import made (`progetto-<hex>`).
pub(crate) fn is_added_project(name: &str) -> bool {
    project_re().fullmatch(name).is_some()
}

/// The name of the folder that holds a person's added projects, under the projects folder.
pub(crate) fn owner_folder(user: &Value) -> Option<String> {
    owner_hash(user).ok().map(|digest| digest[..24].to_string())
}

fn project_re() -> &'static pycompat::re::Re {
    pycompat::pyre!(r"progetto-[0-9a-f]{12}")
}

impl ProjectSessions {
    pub fn new(base: &Path, key_path: &Path, host: HostConfig, runner: PathBuf) -> ProjectSessions {
        // Test isolation: never the founder's Projects/ or native-project-access.
        crate::resident_model::io::guard_support(base);
        crate::resident_model::io::guard_support(key_path);
        ProjectSessions {
            base: paths::absolute(base),
            key_path: paths::absolute(key_path),
            host,
            runner,
            key: Mutex::new(None),
            state: Mutex::new(State::default()),
            chat: Box::new(chat_projects::production),
            #[cfg(test)]
            hooks: Mutex::new(TestHooks::default()),
        }
    }

    pub fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Called at host startup, before the native picker can send requests.
    pub fn prepare(&self) -> Res<()> {
        let _state = self.lock();
        safe_directory(&self.base)?;
        safe_directory(&paths::parent(&self.key_path))?;
        // The key is generated before the file exists, so a failed generation leaves no empty key file.
        let fresh = if paths_exists(&self.key_path) { None } else { Some(token_hex()?) };
        match open(&self.key_path, libc::O_WRONLY | libc::O_CREAT | libc::O_EXCL | libc::O_NOFOLLOW, 0o600) {
            Err(e) if e.is("FileExistsError") => {}
            Err(e) => return Err(e),
            Ok(fd) => {
                let token = match fresh {
                    Some(token) => token,
                    None => token_hex()?, // created between the check and the open
                };
                write_all(fd.0, token.as_bytes())?
            }
        }
        let source = open(&self.key_path, libc::O_RDONLY | libc::O_NOFOLLOW, 0)?;
        let info = fstat(source.0)?;
        if (info.st_mode & libc::S_IFMT) != libc::S_IFREG || info.st_uid != getuid() || (info.st_mode & 0o7777) != 0o600 || info.st_nlink != 1 {
            return Err(SessError::session("unsafe_native_access"));
        }
        let key = read_up_to(source.0, 65)?;
        drop(source);
        if !(key.len() == 64 && key.iter().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))) {
            return Err(SessError::session("unsafe_native_access"));
        }
        *self.key.lock().unwrap_or_else(|e| e.into_inner()) = Some(key);
        Ok(())
    }

    /// `self._key` (the bridge's view of the loaded key).
    pub fn key(&self) -> Option<Vec<u8>> {
        self.key.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    pub fn authorize(&self, user: &Value, window: &Value, native_key: &Value) -> Res<()> {
        let window_re = pycompat::pyre!(r"[0-9a-fA-F]{8}(?:-[0-9a-fA-F]{4}){3}-[0-9a-fA-F]{12}");
        let key_re = pycompat::pyre!(r"[0-9a-f]{64}");
        let user_ok = match pyobj::py_str(user) {
            Some(s) => {
                let n = s.units().len();
                n > 0 && n <= 128
            }
            None => false,
        };
        let key = self.key();
        let ok = user_ok
            && fullmatch(window_re, window)
            && fullmatch(key_re, native_key)
            && key.is_some_and(|k| constant_time_eq(&k, plain_str(native_key).unwrap_or("").as_bytes()));
        if !ok {
            return Err(SessError::session("native_selection_required"));
        }
        Ok(())
    }

    /// `authorize` for the chat's session (chat protocol §2.2), which already proved the caller is
    /// this Mac's person: the same user and window checks, no native key.
    pub fn authorize_chat(&self, user: &Value, window: &Value) -> Res<()> {
        let window_re = pycompat::pyre!(r"[0-9a-fA-F]{8}(?:-[0-9a-fA-F]{4}){3}-[0-9a-fA-F]{12}");
        let user_ok = pyobj::py_str(user).is_some_and(|s| (1..=128).contains(&s.units().len()));
        if !(user_ok && fullmatch(window_re, window)) {
            return Err(SessError::session("native_selection_required"));
        }
        Ok(())
    }

    /// `_owner(user)`
    pub fn owner(&self, user: &Value) -> Res<PathBuf> {
        let digest = owner_hash(user)?;
        safe_directory(&self.base.join(&digest[..24]))
    }

    fn workspace(&self, root: &Path) -> Res<Workspace> {
        let mut workspace = Workspace::new(root, &self.host)?;
        workspace.set_data_store_factory(earendel_data::WorkspaceStore::factory(self.runner.clone()));
        Ok(workspace)
    }

    /// The workspace of any project of the account, imported or made by Arc (no import metadata):
    /// for the actions that never read the metadata (preview, the copied data).
    fn project_workspace(&self, user: &Value, project_id: &Value) -> Res<Workspace> {
        self.workspace(&self.project_root(user, project_id)?)
    }

    /// The new chat's jobs when `user` is the person the chat belongs to.
    fn chat_of(&self, user: &Value) -> Option<chat_projects::ChatProjects> {
        (self.chat)().filter(|chat| user.as_str() == Some(chat.person.as_str()))
    }

    /// A project of the new chat (`chat/<name>`): `invalid_project` for a malformed id, else
    /// `project_not_found` unless the chat's job table names that folder and `user` is the chat's.
    fn chat_root(&self, user: &Value, id: &str) -> Res<PathBuf> {
        if let Some((name, slug)) = lane_of(id) {
            return self.chat_lane(user, name, slug);
        }
        let name = chat_projects::name_of(id).ok_or_else(|| SessError::session("invalid_project"))?;
        let not_found = || SessError::session("project_not_found");
        let chat = self.chat_of(user).ok_or_else(not_found)?;
        let root = self.base.join(chat_projects::FOLDER);
        if paths::is_symlink(&root)? || !chat_projects::folders(&root, &chat.jobs).iter().any(|(n, _)| n == name) {
            return Err(not_found());
        }
        let dir = root.join(name);
        if paths::is_symlink(&dir)? || !paths::is_dir(&dir)? {
            return Err(not_found());
        }
        Ok(dir)
    }

    /// A worktree lane of a chat's project (`chat/<name>/.worktrees/<slug>`, contract §4.9): a
    /// folder, no link, that one of the chat's jobs worked in, and `user` is the chat's person.
    fn chat_lane(&self, user: &Value, name: &str, slug: &str) -> Res<PathBuf> {
        let not_found = || SessError::session("project_not_found");
        let chat = self.chat_of(user).ok_or_else(not_found)?;
        let project = self.base.join(chat_projects::FOLDER).join(name);
        let lanes = project.join(crate::git::LANES);
        let dir = lanes.join(slug);
        for step in [&project, &lanes, &dir] {
            if paths::is_symlink(step)? || !paths::is_dir(step)? {
                return Err(not_found());
            }
        }
        let canonical = dir.canonicalize().map_err(|_| not_found())?;
        if !chat.jobs.iter().any(|j| j.dir.canonicalize().is_ok_and(|d| d == canonical)) {
            return Err(not_found());
        }
        Ok(dir)
    }

    /// `_project(user, project_id)`: the workspace and its import metadata (for a project of the
    /// new chat, which has none, only its id).
    pub fn project(&self, user: &Value, project_id: &Value) -> Res<(Workspace, Value)> {
        if let Some(id) = plain_str(project_id).filter(|id| chat_projects::is_chat_id(id)) {
            let root = self.chat_root(user, id)?;
            return Ok((self.workspace(&root)?, json!({"project_id": id})));
        }
        if !fullmatch(project_re(), project_id) {
            return Err(SessError::session("invalid_project"));
        }
        let root = self.owner(user)?.join(plain_str(project_id).unwrap_or(""));
        if paths::is_symlink(&root)? || !paths::is_dir(&root)? {
            return Err(SessError::session("project_not_found"));
        }
        let workspace = self.workspace(&root)?;
        let read = (|| -> Res<Value> {
            // It holds one row per copied file, so a repository of thousands of files makes it
            // larger than one source (audit 2026-11-29: 2,500 files read as project_not_found).
            let raw = workspace.bytes(".earendel/import.json", true, earendel_sandbox::MAX_ARCHIVE_BYTES)?;
            let value = pyobj::loads_bytes(&raw, &pyobj::Loads::default()).map_err(|e| SessError::new(e.kind, e.msg))?;
            let owner = owner_hash(user)?;
            if !pyobj::is_dict(&value)
                || dict_get(&value, "project_id") != Some(project_id)
                || dict_get(&value, "owner") != Some(&Value::String(owner))
            {
                return Err(SessError::new("ValueError", ""));
            }
            Ok(value)
        })();
        match read {
            Ok(value) => Ok((workspace, value)),
            Err(e) if e.is("ValueError") || e.is("OSError") => Err(SessError::session("project_not_found")),
            Err(e) => Err(e),
        }
    }

    /// Only read the imported name. Arc-created folders have a stable public id and do not
    /// need a Workspace, a toolchain probe or a recursive file inventory to be selected.
    pub fn project_choices(&self, user: &Value) -> Res<Value> {
        let owner = self.owner(user)?;
        let digest = owner_hash(user)?;
        let mut names = paths::list_dir(&owner)?;
        names.sort();
        let mut projects = Vec::new();
        for entry in names {
            let Some(id) = entry.to_str() else { continue };
            if project_re().fullmatch(id).is_none() {
                continue;
            }
            let root = owner.join(id);
            if paths::is_symlink(&root)? || !paths::is_dir(&root)? {
                continue;
            }
            let root = earendel_sandbox::fsops::Root::from_resolved(root);
            let metadata = root.bytes(".earendel/import.json", true, earendel_sandbox::MAX_ARCHIVE_BYTES).ok()
                .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok());
            let name = metadata.as_ref()
                .filter(|m| m["owner"].as_str() == Some(digest.as_str()) && m["project_id"].as_str() == Some(id))
                .and_then(|m| m["name"].as_str()).unwrap_or(id);
            projects.push(json!({"project_id": id, "name": name}));
        }
        if let Some(chat) = self.chat_of(user) {
            let root = self.base.join(chat_projects::FOLDER);
            let folders: Vec<String> = chat_projects::folders(&root, &chat.jobs).into_iter().map(|(name, _)| name).collect();
            for (name, (shown, request)) in folders.iter().zip(chat_projects::shown_names(&root, &folders)) {
                let mut project = json!({"project_id": format!("{}{name}", chat_projects::PREFIX), "name": shown.unwrap_or_else(|| name.clone())});
                // The request the job made it for: the sidebar's tip (a project has a short name, 2026-12-10).
                if let Some(request) = request {
                    project["request"] = json!(request);
                }
                projects.push(project);
            }
        }
        Ok(json!({"projects": projects}))
    }

    pub fn list_projects(&self, user: &Value) -> Res<Value> {
        let _state = self.lock();
        let owner = self.owner(user)?;
        let mut names = paths::list_dir(&owner)?;
        names.sort();
        let mut projects = Vec::new();
        for name in names {
            let Some(name) = name.to_str() else { continue };
            if project_re().fullmatch(name).is_none() {
                continue;
            }
            let id = Value::String(name.to_string());
            let listed = self.project(user, &id).and_then(|(workspace, value)| Ok((workspace.list_files()?, workspace, value)));
            let (rows, workspace, value) = match listed {
                Ok(found) => found,
                Err(e) if e.is("ProjectSessionError") || e.is("ValueError") || e.is("OSError") => {
                    if let Some(project) = self.arc_project(&owner, name)? {
                        projects.push(project);
                    }
                    continue;
                }
                Err(e) => return Err(e),
            };
            let item = |key: &str| dict_get(&value, key).cloned().ok_or_else(|| SessError::new("KeyError", format!("'{key}'")));
            let mut project = Map::new();
            project.insert("project_id".into(), item("project_id")?);
            project.insert("name".into(), item("name")?);
            project.insert("file_count".into(), json!(rows.len()));
            project.insert("excluded_count".into(), item("excluded_count")?);
            project.insert("kind".into(), json!(project_kind(rows.iter().map(|row| row.path.as_str()))));
            // Where it comes from: static analysis reads an imported project's owner receipt.
            project.insert("imported".into(), json!(true));
            if let Some(binding) = selected_data_binding(&workspace)? {
                project.insert("selected_data".into(), binding);
            }
            projects.push(Value::Object(project));
        }
        if let Some(chat) = self.chat_of(user) {
            let root = self.base.join(chat_projects::FOLDER);
            let folders = chat_projects::folders(&root, &chat.jobs);
            let names: Vec<String> = folders.iter().map(|(name, _)| name.clone()).collect();
            for ((name, conversations), (shown, request)) in folders.into_iter().zip(chat_projects::shown_names(&root, &names)) {
                let Some(mut project) = self.arc_project(&root, &name)? else { continue };
                project["project_id"] = json!(format!("{}{name}", chat_projects::PREFIX));
                project["conversations"] = json!(conversations);
                if let Some(shown) = shown {
                    project["name"] = json!(shown);
                }
                if let Some(request) = request {
                    project["request"] = json!(request);
                }
                if let Some(binding) = selected_data_binding(&self.workspace(&root.join(&name))?)? {
                    project["selected_data"] = binding;
                }
                projects.push(project);
            }
        }
        Ok(json!({"projects": projects}))
    }

    /// A project Arc made in this account's folder (no import metadata), listed so its name can be
    /// copied into a chat like an imported one (S4 row 23, 2026-10-29). Named by its newest source
    /// change and its first sources. Before its first write the owner can already select the
    /// folder and grant or withdraw cloud consent; the menu shows the project id next to its name.
    fn arc_project(&self, owner: &Path, name: &str) -> Res<Option<Value>> {
        let root = owner.join(name);
        if paths::is_symlink(&root)? || !paths::is_dir(&root)? {
            return Ok(None);
        }
        let rows = match self.workspace(&root).and_then(|workspace| Ok(workspace.list_files()?)) {
            Ok(rows) => rows,
            Err(e) if e.is("ValueError") || e.is("OSError") || e.is("WorkspaceError") => return Ok(None),
            Err(e) => return Err(e),
        };
        if rows.is_empty() {
            return Ok(Some(json!({"project_id": name, "name": "Arc", "file_count": 0, "excluded_count": 0, "kind": "other", "imported": false})));
        }
        let newest = rows
            .iter()
            .filter_map(|row| std::fs::symlink_metadata(root.join(&row.path)).and_then(|m| m.modified()).ok())
            .max()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_secs_f64())
            .unwrap_or(0.0);
        let [year, month, day, hour, minute, _] = crate::resident_model::io::local_time(newest);
        let mut sources: Vec<&str> = rows.iter().map(|row| row.path.as_str()).collect();
        sources.sort();
        let shown = sources.iter().take(2).copied().collect::<Vec<_>>().join(", ");
        // In the app's language: Background activity shows this name as a heading (live 2026-11-30).
        let more = if sources.len() > 2 { format!(" {}", crate::language::trf!("e altri {}", sources.len() - 2)) } else { String::new() };
        Ok(Some(json!({
            "project_id": name,
            "name": format!("Arc · {year:04}-{month:02}-{day:02} {hour:02}:{minute:02} · {shown}{more}"),
            "file_count": rows.len(),
            "excluded_count": 0,
            "kind": project_kind(rows.iter().map(|row| row.path.as_str())),
            "imported": false,
        })))
    }

    /// Host-only frozen job input: metadata only, no binary path capability.
    pub fn migration_binding(&self, user: &Value, project_id: &Value) -> Res<Option<Value>> {
        let _state = self.lock();
        let workspace = self.project_workspace(user, project_id)?;
        selected_data_binding(&workspace)
    }

    pub fn import_selected_data(&self, resources: &dyn Resources, user: &Value, _window: &Value, project_id: &Value, path: &Value, closed_confirmed: &Value) -> Res<Value> {
        if closed_confirmed != &Value::Bool(true) {
            return Err(SessError::data("closed_source_required"));
        }
        let path = valid_selection(path, "invalid_selected_data")?;
        let mut state = self.lock();
        let mut workspace = self.project_workspace(user, project_id)?;
        self.stop_project_locked(&mut state, resources, &workspace.root().to_string_lossy())?;
        #[cfg(test)]
        if let Some(check) = self.hooks.lock().unwrap().before_import.as_ref() {
            check();
        }
        let actual = workspace.import_copied_data(Path::new(&paths::normalize(&path)), true, None)?;
        let field = |key: &str| actual.get(key).cloned().ok_or_else(|| SessError::new("KeyError", format!("'{key}'")));
        let reference = json!({"format": 1, "data_id": field("data_id")?, "original_sha256": field("original_sha256")?});
        let payload = pycompat::json::Dumps::new().sorted(true).compact().dumps(&reference);
        #[cfg(test)]
        if self.hooks.lock().unwrap().atomic_fails {
            return Err(SessError::os(libc::EIO));
        }
        workspace.atomic(".earendel/selected-data.json", payload.as_bytes(), true, 0o600)?;
        Ok(json!({"project_id": project_id, "selected_data": selected_data_binding(&workspace)?}))
    }

    pub fn inspect_selected_data(&self, user: &Value, project_id: &Value) -> Res<Value> {
        Ok(json!({"project_id": project_id, "selected_data": self.migration_binding(user, project_id)?}))
    }

    pub fn rollback_selected_data(&self, resources: &dyn Resources, user: &Value, _window: &Value, project_id: &Value) -> Res<Value> {
        let mut state = self.lock();
        let mut workspace = self.project_workspace(user, project_id)?;
        self.stop_project_locked(&mut state, resources, &workspace.root().to_string_lossy())?;
        let binding = selected_data_binding(&workspace)?.ok_or_else(|| SessError::session("selected_data_required"))?;
        let data_id = binding["data_id"].as_str().unwrap_or("").to_string();
        workspace.rollback_copied_data(&data_id, None)?;
        Ok(json!({"project_id": project_id, "selected_data": selected_data_binding(&workspace)?}))
    }

    /// The folder of one of this account's Arc projects, created by a chat or imported.
    fn project_root(&self, user: &Value, project_id: &Value) -> Res<PathBuf> {
        if let Some(id) = plain_str(project_id).filter(|id| chat_projects::is_chat_id(id)) {
            return self.chat_root(user, id);
        }
        // A worktree lane of an added project (`progetto-<hex>/.worktrees/<slug>`, §4.9).
        if let Some((name, slug)) = plain_str(project_id).and_then(|id| id.split_once(&format!("/{}/", crate::git::LANES))) {
            if !is_added_project(name) || chat_projects::name_of(&format!("{}{slug}", chat_projects::PREFIX)).is_none() {
                return Err(SessError::session("invalid_project"));
            }
            let project = self.owner(user)?.join(name);
            let lanes = project.join(crate::git::LANES);
            let dir = lanes.join(slug);
            for step in [&project, &lanes, &dir] {
                if paths::is_symlink(step)? || !paths::is_dir(step)? {
                    return Err(SessError::session("project_not_found"));
                }
            }
            return Ok(dir);
        }
        if !fullmatch(project_re(), project_id) {
            return Err(SessError::session("invalid_project"));
        }
        let root = self.owner(user)?.join(plain_str(project_id).unwrap_or(""));
        if paths::is_symlink(&root)? || !paths::is_dir(&root)? {
            return Err(SessError::session("project_not_found"));
        }
        Ok(root)
    }

    /// The files the project's last Arc job changed, each with its diff against the pre-job
    /// state (`earendel_job::journal::review`).
    pub fn review_last_job(&self, user: &Value, project_id: &Value) -> Res<Value> {
        let _state = self.lock();
        let root = self.project_root(user, project_id)?;
        let mut review = earendel_job::journal::review(&root).map_err(|e| SessError::new("OSError", e.to_string()))?;
        review["project_id"] = project_id.clone();
        Ok(review)
    }

    /// Bring the project back to before its last Arc job. Previews of the project stop first; a
    /// refusal (`RestoreRefused`, 409) touches nothing.
    pub fn restore_last_job(&self, resources: &dyn Resources, user: &Value, _window: &Value, project_id: &Value, job_id: &Value) -> Res<Value> {
        let Some(job_id) = plain_str(job_id).filter(|id| !id.is_empty() && id.len() <= 64 && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')) else {
            return Err(SessError::session("invalid_project_request"));
        };
        let mut state = self.lock();
        let root = self.project_root(user, project_id)?;
        self.stop_project_locked(&mut state, resources, &root.to_string_lossy())?;
        let mut workspace = self.workspace(&root)?;
        let outcome = earendel_job::journal::restore(&root, job_id, &mut workspace);
        match outcome {
            Ok(mut restored) => {
                restored["project_id"] = project_id.clone();
                crate::chat_v1::gate::jobs_changed(&root, project_id, &restored, false);
                Ok(restored)
            }
            Err(refusal) => Err(SessError::new("RestoreRefused", json!({"reason": refusal.reason(), "paths": refusal.paths()}).to_string())),
        }
    }

    /// [`restore_last_job`] with its options: `skip_changed` (true: files changed outside Arc stay
    /// and are listed), `last_job_id` (undo `job_id` and every newer job, newest first, when the
    /// newest is still `last_job_id`).
    pub fn restore_job(&self, resources: &dyn Resources, user: &Value, _window: &Value, project_id: &Value, body: &Value) -> Res<Value> {
        let id_of = |v: &Value| plain_str(v).filter(|id| !id.is_empty() && id.len() <= 64 && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')).map(str::to_string);
        let job_id = id_of(&body["job_id"]).ok_or_else(|| SessError::session("invalid_project_request"))?;
        let skip = match &body["skip_changed"] {
            Value::Null => false,
            Value::Bool(b) => *b,
            _ => return Err(SessError::session("invalid_project_request")),
        };
        let last = match &body["last_job_id"] {
            Value::Null => None,
            v => Some(id_of(v).ok_or_else(|| SessError::session("invalid_project_request"))?),
        };
        let mut state = self.lock();
        let root = self.project_root(user, project_id)?;
        self.stop_project_locked(&mut state, resources, &root.to_string_lossy())?;
        let mut workspace = self.workspace(&root)?;
        let outcome = match last {
            Some(last) => earendel_job::journal::restore_through(&root, &job_id, &last, &mut workspace, skip),
            None => earendel_job::journal::restore_files(&root, &job_id, &mut workspace, skip),
        };
        match outcome {
            Ok(mut restored) => {
                restored["project_id"] = project_id.clone();
                crate::chat_v1::gate::jobs_changed(&root, project_id, &restored, false);
                Ok(restored)
            }
            Err(refusal) => Err(SessError::new("RestoreRefused", json!({"reason": refusal.reason(), "paths": refusal.paths()}).to_string())),
        }
    }

    /// Redo the project's last undo (`earendel_job::journal::redo`); refusals touch nothing.
    pub fn redo_job(&self, resources: &dyn Resources, user: &Value, _window: &Value, project_id: &Value, job_id: &Value) -> Res<Value> {
        let Some(job_id) = plain_str(job_id).filter(|id| !id.is_empty() && id.len() <= 64 && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')) else {
            return Err(SessError::session("invalid_project_request"));
        };
        let mut state = self.lock();
        let root = self.project_root(user, project_id)?;
        self.stop_project_locked(&mut state, resources, &root.to_string_lossy())?;
        let mut workspace = self.workspace(&root)?;
        let outcome = earendel_job::journal::redo(&root, job_id, &mut workspace);
        match outcome {
            Ok(mut redone) => {
                redone["project_id"] = project_id.clone();
                crate::chat_v1::gate::jobs_changed(&root, project_id, &redone, true);
                Ok(redone)
            }
            Err(refusal) => Err(SessError::new("RestoreRefused", json!({"reason": refusal.reason(), "paths": refusal.paths()}).to_string())),
        }
    }

    pub fn import_selected(&self, user: &Value, _window: &Value, path: &Value) -> Res<Value> {
        let path = valid_selection(path, "invalid_selected_project")?;
        let _state = self.lock();
        let project_id = format!("progetto-{}", &crate::resident_model::io::uuid4_hex()[..12]);
        let destination = self.owner(user)?.join(&project_id);
        let selected = paths::normalize(&path);
        // An import has no limit on how many files it copies, so a folder that holds whole
        // projects and more (the home folder, a volume, a top folder of the Mac) is refused at once
        // with its reason instead of being copied (audit 2026-11-29).
        if not_a_project_folder(&selected) {
            return Err(SessError::new("ProjectImportError", "not_a_project_folder"));
        }
        // A folder that is a repository (its top level, with a commit) is worked on in place, as
        // Hermes and Claude do (Giuseppe 2026-12-10): the project folder is a worktree of the
        // person's repository on a branch of Earendel's own; their checkout stays as it is.
        if let Some(adopted) = self.adopt_repository(user, &selected, &destination, &project_id)? {
            return Ok(adopted);
        }
        let receipt = developer_projects::import_project(
            Some(&selected),
            Some(&destination.to_string_lossy()),
            &|| Ok(false),
            Limits::default(),
            &Probes::default(),
        )
        .map_err(import_error)?;
        // Listed as a project whose files may be many and need not all be sources (the mark the
        // protected terminal leaves), whatever level it is opened at later: an ordinary repository
        // holds more than the strict listing admits (audit 2026-11-29). A copy that cannot be
        // opened is removed: it was made just now and is nobody's yet.
        let mut workspace = match Workspace::new_at(&destination, &self.host, earendel_sandbox::terminal::Terminal::Protected) {
            Ok(workspace) => workspace,
            Err(error) => {
                let _ = std::fs::remove_dir_all(&destination);
                return Err(error.into());
            }
        };
        workspace.set_data_store_factory(earendel_data::WorkspaceStore::factory(self.runner.clone()));
        // How to build, test and run the copy, from its own files. Best effort: without a recipe
        // the job keeps its default checks, and Ricetta detects it again on demand.
        let _ = workspace.write_recipe();
        let name = paths::name(&selected);
        let name = pycompat::text::head(&name, 128);
        let name = if name.is_empty() { "Progetto locale" } else { name };
        let receipt = receipt.to_value();
        let excluded_count: i64 = receipt["excluded"]["counts"].as_object().map(|m| m.values().filter_map(Value::as_i64).sum()).unwrap_or(0);
        let value = json!({
            "project_id": project_id,
            "name": name,
            "owner": owner_hash(user)?,
            "file_count": receipt["files"].as_array().map(Vec::len).unwrap_or(0),
            "excluded_count": excluded_count,
            "source_fingerprint": receipt["source_fingerprint"],
            "import_receipt": receipt,
        });
        private_json(&destination.join(".earendel/import.json"), &value)?;
        // What was left out, each by name with its reason (a folder once, not its contents): the
        // panel names them, since one may be a real source (audit 2026-11-29: a bare count).
        // Only when there is something: the reply otherwise keeps its shape.
        let mut reply = json!({"project_id": value["project_id"], "name": value["name"], "file_count": value["file_count"],
                  "excluded_count": value["excluded_count"]});
        if receipt["excluded"]["rows"].as_array().is_some_and(|rows| !rows.is_empty()) {
            reply["excluded"] = receipt["excluded"]["rows"].clone();
        }
        Ok(reply)
    }

    /// [`Self::import_selected`] of a folder that is a repository: a worktree of it at
    /// `destination` on `earendel/<name>`, its import metadata and the reply (with `git`: the
    /// branch, the commit it starts from and how many uncommitted changes stayed in the person's
    /// own folder). None when the folder is not such a repository or this Mac has no git.
    fn adopt_repository(&self, user: &Value, selected: &str, destination: &Path, project_id: &str) -> Res<Option<Value>> {
        let Ok(git) = crate::git::Git::new(&self.base) else { return Ok(None) };
        let selected_dir = Path::new(selected);
        let name = paths::name(selected);
        let name = pycompat::text::head(&name, 128);
        let name = if name.is_empty() { "Progetto locale" } else { name };
        let adopted = match git.adopt(selected_dir, destination, name) {
            Ok(Some(adopted)) => adopted,
            Ok(None) => return Ok(None),
            Err(refused) => return Err(SessError::new("ProjectImportError", refused.message)),
        };
        let file_count = git.run(destination, &["ls-files"]).map(|o| o.stdout.lines().count()).unwrap_or(0);
        let in_place = json!({"source": selected, "branch": adopted.branch, "head": adopted.head, "uncommitted_left": adopted.uncommitted});
        let opened = (|| -> Res<()> {
            let mut workspace = Workspace::new_at(destination, &self.host, earendel_sandbox::terminal::Terminal::Protected)?;
            workspace.set_data_store_factory(earendel_data::WorkspaceStore::factory(self.runner.clone()));
            let _ = workspace.write_recipe();
            let value = json!({
                "project_id": project_id,
                "name": name,
                "owner": owner_hash(user)?,
                "file_count": file_count,
                "excluded_count": 0,
                "source_fingerprint": adopted.head,
                "in_place": in_place,
            });
            private_json(&destination.join(".earendel/import.json"), &value)
        })();
        // A project that cannot be opened is nobody's yet: its worktree and branch go, made just now.
        if let Err(error) = opened {
            git.unadopt(selected_dir, destination, &adopted);
            return Err(error);
        }
        Ok(Some(json!({"project_id": project_id, "name": name, "file_count": file_count, "excluded_count": 0, "git": in_place})))
    }

    /// The copy's recipe and its readable text (detected now when the copy has none yet). Like
    /// the undo, any project of the account: imported or made by Arc (no import metadata).
    pub fn recipe(&self, user: &Value, project_id: &Value) -> Res<Value> {
        let _state = self.lock();
        let mut workspace = self.workspace(&self.project_root(user, project_id)?)?;
        let recipe = match workspace.read_recipe()? {
            Some(recipe) => recipe,
            None => workspace.write_recipe()?,
        };
        let text = earendel_sandbox::recipe::render(&recipe);
        Ok(json!({"project_id": project_id, "recipe": recipe, "text": text}))
    }

    /// The person's edit of the recipe commands (`{step: line}`, an empty line removes a step).
    pub fn edit_recipe(&self, resources: &dyn Resources, user: &Value, _window: &Value, project_id: &Value, commands: &Value) -> Res<Value> {
        let mut state = self.lock();
        let mut workspace = self.workspace(&self.project_root(user, project_id)?)?;
        self.stop_project_locked(&mut state, resources, &workspace.root().to_string_lossy())?;
        let recipe = workspace.edit_recipe(commands)?.map_err(SessError::session)?;
        let text = earendel_sandbox::recipe::render(&recipe);
        Ok(json!({"project_id": project_id, "recipe": recipe, "text": text}))
    }

    pub fn start_preview(&self, resources: &dyn Resources, user: &Value, window: &Value, project_id: &Value) -> Res<Value> {
        let mut state = self.lock();
        self.stop_window_locked(&mut state, resources, window, Some(user))?;
        let workspace = self.project_workspace(user, project_id)?;
        let root = workspace.root().to_string_lossy().into_owned();
        // Editing/checking the same copy must stop its preview first.
        self.stop_project_locked(&mut state, resources, &root)?;
        let has_server = workspace.list_files()?.iter().any(|row| row.path == "server.mjs");
        let shared = resources.open(workspace.root())?;
        let api = if has_server { Some(resources.new_api(&shared)?) } else { None };
        let mut preview = None;
        let started = (|| -> Res<Map<String, Value>> {
            let lease = match &api {
                Some(api) => Some(resources.start_api(api)?),
                None => None,
            };
            preview = Some(resources.new_preview(&shared, lease.as_ref())?);
            resources.start_preview(preview.as_ref().expect("set above"))
        })();
        let key = (text(user), text(window));
        match started {
            Err(error) => {
                // Preserve cleanup authority if a startup failure cannot yet be
                // reaped, so native Stop can retry the exact owned resources.
                state.set(key.clone(), Owned { root, preview: preview.clone(), api: api.clone() });
                stop_resources(resources, preview.as_ref(), api.as_ref())?;
                state.delete(&key);
                Err(error)
            }
            Ok(mut result) => {
                state.set(key, Owned { root, preview, api: api.clone() });
                result.insert("api_connected".into(), Value::Bool(api.is_some()));
                Ok(Value::Object(result))
            }
        }
    }

    fn stop_window_locked(&self, state: &mut State, resources: &dyn Resources, window: &Value, user: Option<&Value>) -> Res<Value> {
        let window = text(window);
        let user = user.filter(|u| !u.is_null()).map(text);
        for (key, owned) in state.previews.clone() {
            if key.1 == window && user.as_ref().is_none_or(|u| *u == key.0) {
                stop_resources(resources, owned.preview.as_ref(), owned.api.as_ref())?;
                state.delete(&key);
            }
        }
        Ok(json!({"stopped": true}))
    }

    pub fn stop_window(&self, resources: &dyn Resources, window: &Value, user: Option<&Value>) -> Res<Value> {
        let mut state = self.lock();
        self.stop_window_locked(&mut state, resources, window, user)
    }

    fn stop_project_locked(&self, state: &mut State, resources: &dyn Resources, root: &str) -> Res<()> {
        let root = paths::normalize(&paths::absolute(Path::new(root)).to_string_lossy());
        for (key, owned) in state.previews.clone() {
            if root == owned.root {
                stop_resources(resources, owned.preview.as_ref(), owned.api.as_ref())?;
                state.delete(&key);
            }
        }
        Ok(())
    }

    pub fn stop_project(&self, resources: &dyn Resources, root: &str) -> Res<()> {
        let mut state = self.lock();
        self.stop_project_locked(&mut state, resources, root)
    }

    pub fn stop_all(&self, resources: &dyn Resources) -> Res<()> {
        let mut state = self.lock();
        let mut error = None;
        for (key, owned) in state.previews.clone() {
            match stop_resources(resources, owned.preview.as_ref(), owned.api.as_ref()) {
                Err(e) if !e.is("Exception") => return Err(e),
                Err(e) => {
                    error.get_or_insert(e);
                }
                Ok(()) => state.delete(&key),
            }
        }
        match error {
            Some(e) => Err(e),
            None => Ok(()),
        }
    }
}

/// Python's `hmac.compare_digest`.
fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// A folder an import refuses because it holds far more than one project: `/`, a folder right
/// under it (/Users, /Applications, /Volumes…), a volume (/Volumes/<name>), a home folder
/// (/Users/<name>) and the person's own home.
pub fn not_a_project_folder(selected: &str) -> bool {
    let parts: Vec<&str> = selected.split('/').filter(|p| !p.is_empty()).collect();
    let home = earendel_sandbox::workspace::home();
    parts.len() <= 1
        || (parts.len() == 2 && matches!(parts[0], "Volumes" | "Users" | "private" | "System" | "Library"))
        || selected.trim_end_matches('/') == home.trim_end_matches('/')
}

/// The selected path checks of `import_selected` / `import_selected_data`.
fn valid_selection(path: &Value, reason: &str) -> Res<String> {
    let Some(s) = pyobj::py_str(path) else { return Err(SessError::session(reason)) };
    let text = match s {
        pyobj::PyStr::Plain(t) => t.to_string(),
        pyobj::PyStr::Lone(_) => {
            // `path.encode('utf-8')` raises before the length check.
            if s.units().is_empty() {
                return Err(SessError::session(reason));
            }
            return Err(SessError::new("UnicodeEncodeError", "'utf-8' codec can't encode character: surrogates not allowed"));
        }
    };
    if text.is_empty() || text.len() > 4096 || !text.starts_with('/') {
        return Err(SessError::session(reason));
    }
    Ok(text)
}

/// `_stop_resources(preview, api)`: attempt both cleanups even when one is pending; retain the
/// session on failure so the next explicit Stop can retry rather than hide a leak.
pub fn stop_resources(resources: &dyn Resources, preview: Option<&ResourceId>, api: Option<&ResourceId>) -> Res<()> {
    let mut error = None;
    for resource in [preview, api].into_iter().flatten() {
        match resources.stop(resource) {
            Ok(()) => {}
            Err(e) if !e.is("Exception") => return Err(e),
            Err(e) => {
                error.get_or_insert(e);
            }
        }
    }
    match error {
        Some(e) => Err(e),
        None => Ok(()),
    }
}

/// `_selected_data_binding(workspace)`: resolve the private selection and validate its actual
/// current receipt.
pub fn selected_data_binding(workspace: &Workspace) -> Res<Option<Value>> {
    let invalid = || SessError::data("invalid_selected_data");
    let root = earendel_sandbox::fsops::Root::from_resolved(workspace.root().to_path_buf());
    let read = root.parent(".earendel/selected-data.json", false, true, |parent, name| {
        use earendel_sandbox::fsops::Failure;
        use rustix::fs::{FileType, Mode, OFlags};
        let flags = OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC;
        let fd = match rustix::fs::openat(parent, name, flags, Mode::empty()) {
            Ok(fd) => fd,
            Err(rustix::io::Errno::NOENT) => return Ok(None),
            Err(e) => return Err(Failure::Os(e)),
        };
        let info = rustix::fs::fstat(&fd)?;
        if FileType::from_raw_mode(info.st_mode as _) != FileType::RegularFile
            || info.st_nlink != 1
            || info.st_uid != getuid()
            || (info.st_mode & 0o7777) as u32 != 0o600
        {
            return Err(Failure::Os(rustix::io::Errno::INVAL));
        }
        use std::os::fd::AsRawFd;
        read_up_to(fd.as_raw_fd(), 1025).map(Some).map_err(|_| Failure::Os(rustix::io::Errno::IO))
    });
    let raw = match read {
        Ok(None) => return Ok(None),
        Ok(Some(raw)) => raw,
        Err(_) => return Err(invalid()),
    };
    let reference = match pyobj::loads_bytes(&raw, &pyobj::Loads::default()) {
        Ok(v) => v,
        Err(e) if e.kind == "RecursionError" => return Err(SessError::new("RecursionError", e.msg)),
        Err(_) => return Err(invalid()),
    };
    let id_re = pycompat::pyre!(r"data-[0-9a-f]{32}");
    let sha_re = pycompat::pyre!(r"[0-9a-f]{64}");
    if raw.len() > 1024
        || !pyobj::is_dict(&reference)
        || !keys_are(&reference, &["format", "data_id", "original_sha256"])
        || !pyobj::is_int(&reference["format"])
        || pyobj::int_i128(&reference["format"]) != Some(1)
        || !fullmatch(id_re, &reference["data_id"])
        || !fullmatch(sha_re, &reference["original_sha256"])
    {
        return Err(invalid());
    }
    // inspect re-reads the protected receipt and immutable SQLite version;
    // stale/corrupt selections remain errors, never "no data selected".
    let store = earendel_data::DataStore::new(workspace.root()).map_err(data_error)?;
    let actual = earendel_data::workspace_store::to_json(&store.inspect(reference["data_id"].as_str().unwrap_or("")).map_err(data_error)?);
    if actual.get("original_sha256") != Some(&reference["original_sha256"]) {
        return Err(invalid());
    }
    let mut out = Map::new();
    for key in ["data_id", "generation", "original_sha256", "current"] {
        out.insert(key.into(), actual.get(key).cloned().ok_or_else(|| SessError::new("KeyError", format!("'{key}'")))?);
    }
    Ok(Some(Value::Object(out)))
}

/// `chat/<name>/.worktrees/<slug>` → (name, slug), each as the chat names its folders (lowercase
/// letters, digits and `-`); None for anything else.
fn lane_of(id: &str) -> Option<(&str, &str)> {
    let rest = id.strip_prefix(chat_projects::PREFIX)?;
    let (name, slug) = rest.split_once(&format!("/{}/", crate::git::LANES))?;
    chat_projects::name_of(&format!("{}{name}", chat_projects::PREFIX))?;
    chat_projects::name_of(&format!("{}{slug}", chat_projects::PREFIX))?;
    Some((name, slug))
}

// ---------------------------------------------------------------------------------------------
// sessions()

static SESSIONS: OnceLock<ProjectSessions> = OnceLock::new();

/// The projects folder and the native project access key the controller uses.
pub fn session_dirs() -> (PathBuf, PathBuf) {
    let support = crate::resident_model::io::support_dir();
    let base = std::env::var_os("EARENDEL_PROJECTS_DIR").map(PathBuf::from).unwrap_or_else(|| support.join("Projects"));
    let key = std::env::var_os("EARENDEL_NATIVE_PROJECT_ACCESS").map(PathBuf::from).unwrap_or_else(|| support.join("native-project-access"));
    (base, key)
}

/// `sessions()`: the host's controller, from `EARENDEL_PROJECTS_DIR` and
/// `EARENDEL_NATIVE_PROJECT_ACCESS` (defaults in the support folder, [`session_dirs`]).
pub fn sessions(host: impl FnOnce() -> (HostConfig, PathBuf)) -> &'static ProjectSessions {
    SESSIONS.get_or_init(|| {
        let (base, key) = session_dirs();
        let (config, runner) = host();
        ProjectSessions::new(&base, &key, config, runner)
    })
}
