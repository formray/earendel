//! `use_app`: the job sees and uses a window app it built, as a person would (founder, 2026-12-10:
//! the behaviour Hermes Agent showed with Cua, on by default).
//!
//! - The host launches the app itself (a `.app` bundle of the project, an executable or a command)
//!   in a process group of its own, and ends that group with the job. A call that names no window
//!   acts on the launched app's first window.
//! - Like Hermes, it may also list, read and use any other window on the Mac and photograph the whole
//!   screen (founder, 2026-12-10); every such read, click and picture is a fact on the job's card.
//! - Seeing and acting go through Cua's `cua-driver` (MIT, pinned in scripts/bundle-cua-driver.sh),
//!   run as a child MCP server in embedded mode, so macOS asks for the permissions in Earendel's name;
//!   it runs with no network at all ([`NO_NETWORK`]) and with its telemetry and update check off.
//! - The tree it reads includes the app's menu bar (titles only: the driver does not open closed
//!   menus); `menu` runs a menu item by its path.
//! - What was clicked, typed and read becomes facts of the delivery, and the screenshots go to the
//!   card. The host judges nothing (founder decision 2026-11-25).
//! - Without Accessibility or Screen Recording the tool says which is missing and how to turn it on,
//!   asks macOS once, and goes on with what still works (a screenshot without the tree, the tree
//!   without the screenshot), as Hermes did.

use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Write};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Stdio};
use std::sync::{mpsc, Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

mod sequence;
mod pointer;
mod chrome_pipe;
pub mod browser;

pub const NAME: &str = "use_app";
/// `EARENDEL_USE_APP`: `0`/`off` takes the tool away, `1`/`on` offers it; unset, the settings decide.
pub const SWITCH: &str = "EARENDEL_USE_APP";
/// The key of developer-settings.json: on unless it says `false`.
pub const KEY: &str = "use_app";
/// (required, optional).
pub const ARGUMENTS: (&[&str], &[&str]) = (&["action"], &["command", "window", "target", "text", "path", "steps"]);
/// The driver binary for tests and development; the app uses the one beside earendel-host.
pub const DRIVER_ENV: &str = "EARENDEL_CUA_DRIVER";
/// Where the screenshots and each launched app's output go, inside the project.
pub const PROJECT_DIR: &str = "build/app-use";
/// What one read of a window carries of its tree.
pub const TREE_CHARS: usize = 6000;
/// How long launch waits for the app's first window.
pub const LAUNCH_WAIT: Duration = Duration::from_secs(20);
/// After a click or typing, before the window is read again.
pub const SETTLE: Duration = Duration::from_millis(500);
/// One driver call (an AX walk of a big window takes a few seconds).
pub const CALL_TIMEOUT: Duration = Duration::from_secs(45);
/// Facts listed in the delivery; later ones stay in the job's rows.
pub const FACTS_PER_JOB: usize = 8;
/// Screenshots handed to the card (the last ones).
pub const SHOTS_ON_CARD: usize = 3;

/// The driver's sandbox: everything as the host may, but no network in or out (it would check for
/// updates on GitHub and send PostHog telemetry otherwise: both seen in its binary, 2026-12-10).
pub const NO_NETWORK: &str = "(version 1)\n(allow default)\n(deny network-outbound (remote ip))\n(deny network-inbound (local ip))\n";

/// On unless `value` (the variable's or the setting's) says off.
pub fn switch_on(value: Option<&str>) -> bool {
    crate::env_report::switch_value(value).unwrap_or(true)
}

/// The job's default: on unless `EARENDEL_USE_APP` says off (the app passes its setting).
pub fn from_env() -> bool {
    switch_on(std::env::var(SWITCH).ok().as_deref())
}

/// Short and generic on purpose (the opening is read every turn by local models).
pub fn tool() -> &'static Value {
    static CELL: OnceLock<Value> = OnceLock::new();
    CELL.get_or_init(|| {
        json!({"type": "function", "function": {
            "name": NAME,
            "description": "See and use a window app as a person would, to try what you built against what was asked. launch starts the app you built (a .app bundle in the project, an executable, or a command such as python3 app.py) and lists its windows; windows lists every window on the Mac; read returns a window's controls, text and menu bar, with a screenshot when the Mac allows it; click presses a control. Use one action at a time for numbered rows. Check the current selection after acting. Text may exist off screen; type inserts at the caret without clearing or submitting. Prefer dedicated controls over typing into populated fields; menu runs a menu item; each action reads the window again. screen photographs the whole screen. close quits the apps you launched (they also end with the job).",
            "parameters": {"type": "object", "properties": {
                "action": {"type": "string", "enum": ["launch", "windows", "read", "click", "type", "menu", "screen", "close", "sequence"]},
                "steps": {"type":"array", "minItems":1, "maxItems":6,
                    "description":"sequence: in a launched window, click or type by exact label, or wait for exact visible text. A final wait may observe its replacement. Inspect failures before continuing. Never repeat completed steps.",
                    "items":{"type":"object","additionalProperties":false,"required":["action","target"],"properties":{
                        "action":{"type":"string","enum":["click","type","wait"]},
                        "target":{"type":"string","description":"Exact label or text, never a row number."},
                        "text":{"type":"string","description":"Required for type only."}
                    }}},
                "command": {"type": "string", "description": "launch: a project .app or executable path, or the command that starts the app."},
                "window": {"type": "string", "description": "A window's number from windows or its title (default: the launched app's first window)."},
                "target": {"type": "string", "description": "Single click/type only: a control's [number] from the last read, or its exact label."},
                "text": {"type": "string", "description": "type: the text to write."},
                "path": {"type": "string", "description": "menu: the menu item's path, e.g. File > Save."}
            }, "required": ["action"]}}})
    })
}

fn usable_driver(path: &Path) -> bool {
    path.is_file() && rustix::fs::access(path, rustix::fs::Access::EXEC_OK).is_ok()
}

/// The bundled driver: `EARENDEL_CUA_DRIVER` when set, else `cua-driver/cua-driver` beside the host's
/// binary (Contents/Resources in the app). None when neither exists.
pub fn driver_path() -> Option<PathBuf> {
    if let Ok(path) = std::env::var(DRIVER_ENV) {
        if !path.trim().is_empty() {
            return Some(PathBuf::from(path)).filter(|p| usable_driver(p));
        }
    }
    let beside = std::env::current_exe().ok()?.parent()?.join("cua-driver").join("cua-driver");
    usable_driver(&beside).then_some(beside)
}

#[cfg(test)]
thread_local! {
    /// A job test's driver: the job offers use_app as if the app carried it.
    pub static TEST_DRIVER: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Whether this host carries the driver ([`driver_path`]).
pub fn driver_available() -> bool {
    #[cfg(test)]
    if TEST_DRIVER.with(|c| c.get()) {
        return true;
    }
    driver_path().is_some()
}

/// Whether `pid` belongs to one of the launched process groups `groups` (what close ends).
pub fn launched_by(pid: i32, groups: &[i32]) -> bool {
    if pid <= 1 || groups.is_empty() {
        return false;
    }
    // SAFETY: getpgid only reads the process table.
    let group = unsafe { libc::getpgid(pid) };
    group > 1 && groups.contains(&group)
}

/// Whether process `pid` still runs.
fn alive(pid: i32) -> bool {
    // SAFETY: signal 0 only probes the pid.
    pid > 1 && unsafe { libc::kill(pid, 0) } == 0
}

/// The processes of the launched groups, from the process table (`ps`): the windows are asked for
/// these pids only, so the person's own windows never reach the host.
pub fn members(groups: &[i32]) -> Vec<i32> {
    if groups.is_empty() {
        return Vec::new();
    }
    let out = earendel_child::command("/bin/ps").args(["-axo", "pid=,pgid="]).stdin(Stdio::null()).stderr(Stdio::null()).output();
    let Ok(out) = out else { return groups.to_vec() };
    let mut pids: Vec<i32> = String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter_map(|line| {
            let mut parts = line.split_whitespace();
            let pid: i32 = parts.next()?.parse().ok()?;
            let group: i32 = parts.next()?.parse().ok()?;
            groups.contains(&group).then_some(pid)
        })
        .collect();
    pids.sort_unstable();
    pids.dedup();
    pids
}

// Some apps put the name on an inert radio container and the sole
// press action on an unnamed button below it. Expose that button's own
// snapshot number and the name together. Never synthesize a click or
// choose among siblings. Preserve all other rows exactly as read.
fn radio_leaf(rows: &[&str]) -> Option<String> {
    let parent = *rows.first()?;
    let (indent, row) = parent.split_once("- [")?;
    if !indent.trim().is_empty() { return None; }
    let (id, label) = row.split_once("] AXRadioButton ")?;
    let parent_id = id.parse::<usize>().ok()?;
    let (name, tail) = quoted(label)?;
    if name.trim().is_empty() || !tail.is_empty() { return None; }
    let child = rows.get(1)?.strip_prefix(indent)?.strip_prefix("  - [")?;
    let child_id = child.strip_suffix("] AXButton [actions=[press]]")?;
    if child_id.parse::<usize>().ok()? == parent_id { return None; }
    if rows.get(2).is_some_and(|s| s.len() - s.trim_start().len() > indent.len()) { return None; }
    Some(format!("{indent}- AXRadioButton\n{indent}  - [{child_id}] AXButton {label} [actions=[press]]"))
}

/// The rows of `get_window_state`'s Markdown tree a model reads: every row (the window, its sheets
/// and the app's menu bar), without the header lines.
pub fn window_tree(markdown: &str) -> String {
    let kept: Vec<&str> = markdown.lines().filter(|line| line.trim_start().starts_with("- ")).collect();
    let mut rows = kept.as_slice();
    let mut text = String::new();
    while let Some((line, remaining)) = rows.split_first() {
        if !text.is_empty() { text.push('\n'); }
        if let Some(pair) = radio_leaf(rows) {
            text.push_str(&pair);
            rows = &remaining[1..];
        } else {
            text.push_str(line);
            rows = remaining;
        }
    }
    if text.chars().count() > TREE_CHARS {
        format!("{}\n… (cut at {TREE_CHARS} characters)", text.chars().take(TREE_CHARS).collect::<String>())
    } else {
        text
    }
}

/// One control of the last read.
#[derive(Debug, Clone, PartialEq)]
pub struct Control {
    pub index: i64,
    pub token: String,
    pub role: String,
    pub label: String,
    pub value: String,
}

impl Control {
    /// «button “Add one”» for the facts and the steps.
    pub fn name(&self) -> String {
        let role = self.role.trim_start_matches("AX").to_lowercase();
        let role = match role.as_str() {
            "button" => earendel_i18n::pick("pulsante", "button"),
            "textfield" | "textarea" => earendel_i18n::pick("campo", "field"),
            "checkbox" => earendel_i18n::pick("casella", "checkbox"),
            "menubaritem" | "menuitem" => earendel_i18n::pick("menu", "menu"),
            _ => role.as_str(),
        }
        .to_string();
        let label = if self.label.trim().is_empty() { self.value.trim() } else { self.label.trim() };
        if label.is_empty() {
            format!("{role} [{}]", self.index)
        } else {
            format!("{role} \u{201c}{}\u{201d}", pycompat::text::head(label, 60))
        }
    }
}

/// The quoted string `text` starts with (`\"` kept as a quote) and what follows it.
fn quoted(text: &str) -> Option<(String, &str)> {
    let rest = text.strip_prefix('"')?;
    let mut out = String::new();
    let mut escaped = false;
    for (at, c) in rest.char_indices() {
        match c {
            '\\' if !escaped => escaped = true,
            '"' if !escaped => return Some((out, &rest[at + 1..])),
            _ => {
                out.push(c);
                escaped = false;
            }
        }
    }
    None
}

/// The numbered rows of a read's tree, with the read's `snapshot` (their element token is
/// `snapshot:N`, cua-driver 0.73): `- [1] AXButton "Add one" [actions=[press]]`,
/// `- [2] AXTextField = "Name"`. A row without a number cannot be acted on.
pub fn controls(tree: &str, snapshot: &str) -> Vec<Control> {
    let mut out = Vec::new();
    for line in tree.lines() {
        let row = line.trim_start().trim_start_matches("- ");
        let Some(rest) = row.strip_prefix('[') else { continue };
        let Some((number, rest)) = rest.split_once("] ") else { continue };
        let Ok(index) = number.parse::<i64>() else { continue };
        let (role, mut rest) = rest.split_once(' ').unwrap_or((rest, ""));
        let mut label = String::new();
        let mut value = String::new();
        if let Some((text, after)) = quoted(rest.trim_start()) {
            label = text;
            rest = after;
        }
        if let Some(after) = rest.trim_start().strip_prefix("= ") {
            if let Some((text, _)) = quoted(after) {
                value = text;
            }
        }
        if snapshot.is_empty() {
            continue;
        }
        out.push(Control { index, token: format!("{snapshot}:{index}"), role: role.to_string(), label, value });
    }
    out
}

/// The control `target` names: `[3]` or `3` by number, else a label (exact, then the one that
/// contains it), never one the last read did not show.
pub fn pick_control<'a>(controls: &'a [Control], target: &str) -> Result<&'a Control, String> {
    let wanted = target.trim().trim_start_matches('[').trim_end_matches(']').trim();
    if wanted.is_empty() {
        return Err("Name the control in `target`: its [number] from the last read or its label.".into());
    }
    if let Ok(n) = wanted.parse::<i64>() {
        return controls.iter().find(|c| c.index == n).ok_or_else(|| format!("No control [{n}] in the last read of this window: read it again."));
    }
    let lower = wanted.to_lowercase();
    let same: Vec<&Control> = controls.iter().filter(|c| c.label.trim().to_lowercase() == lower || c.value.trim().to_lowercase() == lower).collect();
    let found = if same.is_empty() { controls.iter().filter(|c| c.label.to_lowercase().contains(&lower)).collect() } else { same };
    match found.as_slice() {
        [one] => Ok(one),
        [] => Err(format!("No control labelled \u{201c}{wanted}\u{201d} in the last read: use its [number].")),
        many => Err(format!("{} controls match \u{201c}{wanted}\u{201d}: use the [number] of one of {}.", many.len(),
                            many.iter().map(|c| format!("[{}]", c.index)).collect::<Vec<_>>().join(", "))),
    }
}

/// The text of an MCP tool result's text parts.
fn text_of(result: &Value) -> String {
    result["content"].as_array().into_iter().flatten().filter(|c| c["type"] == "text").filter_map(|c| c["text"].as_str()).collect::<Vec<_>>().join("\n")
}

/// The first image of an MCP tool result: (bytes, extension).
fn image_of(result: &Value) -> Option<(Vec<u8>, &'static str)> {
    use base64::Engine as _;
    let part = result["content"].as_array()?.iter().find(|c| c["type"] == "image")?;
    let data = base64::engine::general_purpose::STANDARD.decode(part["data"].as_str()?).ok()?;
    let extension = if part["mimeType"].as_str() == Some("image/jpeg") { "jpg" } else { "png" };
    Some((data, extension))
}

/// One MCP `tools/call` of the driver: its result (content, structuredContent, isError).
pub trait Driver: Send {
    fn call(&mut self, tool: &str, arguments: Value) -> Result<Value, String>;
}

/// `cua-driver mcp --direct --embedded` as a child: the runtime lives in the child, which macOS
/// counts as Earendel's (its permissions are the app's), without network.
pub struct McpDriver {
    child: Child,
    stdin: ChildStdin,
    lines: mpsc::Receiver<String>,
    next: u64,
    pointer: Option<pointer::Pointer>,
}

impl McpDriver {
    pub fn start(binary: &Path, home: &Path) -> Result<McpDriver, String> {
        std::fs::create_dir_all(home).map_err(|e| format!("driver folder: {e}"))?;
        let log = std::fs::File::create(home.join("driver.log")).map_err(|e| format!("driver log: {e}"))?;
        let mut command = earendel_child::command("/usr/bin/sandbox-exec");
        command
            .args(["-p", NO_NETWORK])
            .arg(binary)
            .args(["mcp", "--direct", "--embedded", "--host-bundle-id"])
            .arg(host_bundle_id())
            .env_clear()
            .envs(driver_env(home))
            .current_dir(home)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::from(log));
        let mut child = command.spawn().map_err(|e| format!("cua-driver did not start: {e}"))?;
        let stdin = child.stdin.take().ok_or("no driver stdin")?;
        let stdout = child.stdout.take().ok_or("no driver stdout")?;
        let (send, lines) = mpsc::channel();
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                if send.send(line).is_err() {
                    break;
                }
            }
        });
        let mut driver = McpDriver { child, stdin, lines, next: 0, pointer: None };
        driver.request("initialize", json!({"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "earendel", "version": env!("CARGO_PKG_VERSION")}}), Duration::from_secs(30))?;
        driver.send(&json!({"jsonrpc": "2.0", "method": "notifications/initialized"}))?;
        driver.pointer = pointer::Pointer::start(home);
        Ok(driver)
    }

    fn send(&mut self, message: &Value) -> Result<(), String> {
        writeln!(self.stdin, "{message}").and_then(|_| self.stdin.flush()).map_err(|e| format!("cua-driver stopped: {e}"))
    }

    fn request(&mut self, method: &str, params: Value, timeout: Duration) -> Result<Value, String> {
        self.next += 1;
        let id = self.next;
        self.send(&json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}))?;
        let until = Instant::now() + timeout;
        loop {
            let left = until.saturating_duration_since(Instant::now());
            let line = self.lines.recv_timeout(left).map_err(|_| format!("cua-driver did not answer {method} in {}s", timeout.as_secs()))?;
            let Ok(message) = serde_json::from_str::<Value>(&line) else { continue };
            if message["id"].as_u64() != Some(id) {
                continue;
            }
            if let Some(error) = message.get("error") {
                return Err(error["message"].as_str().unwrap_or("driver error").to_string());
            }
            return Ok(message["result"].clone());
        }
    }
}

impl Driver for McpDriver {
    fn call(&mut self, tool: &str, mut arguments: Value) -> Result<Value, String> {
        // Only the transport sees geometry. Pointer failure must never retry,
        // replace or prevent the original control action.
        if let Some(pointer) = self.pointer.as_mut() {
            if tool == "get_window_state" {
                arguments["tree_format"] = json!("both");
            } else if matches!(tool, "click" | "type_text") {
                match pointer.point(tool, &arguments) {
                    None => self.pointer = None,
                    Some(true) if tool == "type_text" && arguments["text"].as_str().is_some_and(|s| s.chars().count() <= 80) => {
                        arguments["delay_ms"] = json!(35);
                    }
                    _ => {}
                }
            }
        }
        let mut reply = self.request("tools/call", json!({"name": tool, "arguments": arguments}), CALL_TIMEOUT)?;
        if tool == "get_window_state" {
            if let Some(pointer) = self.pointer.as_mut() {
                pointer.observe(&arguments, &reply["structuredContent"]);
                if let Some(state) = reply["structuredContent"].as_object_mut() {
                    state.remove("elements");
                }
            }
        }
        Ok(reply)
    }
}

impl Drop for McpDriver {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// The running app's bundle id (an isolated copy has its own), shown by the driver's permission
/// check: macOS sets `__CFBundleIdentifier` for an app's processes.
fn host_bundle_id() -> String {
    std::env::var("__CFBundleIdentifier").ok().filter(|id| !id.trim().is_empty()).unwrap_or_else(|| "com.formray.earendel".into())
}

/// The driver's whole environment: a private home, telemetry and the update check off, embedded.
pub fn driver_env(home: &Path) -> Vec<(String, String)> {
    let home = home.to_string_lossy().into_owned();
    [
        ("HOME", home.as_str()),
        ("TMPDIR", home.as_str()),
        ("PATH", "/usr/bin:/bin:/usr/sbin:/sbin"),
        ("CUA_DRIVER_RS_HOME", home.as_str()),
        ("CUA_DRIVER_TELEMETRY_HOME", home.as_str()),
        ("CUA_DRIVER_RS_TELEMETRY_ENABLED", "0"),
        ("CUA_TELEMETRY_ENABLED", "0"),
        ("CUA_DRIVER_RS_UPDATE_CHECK", "0"),
        ("CUA_DRIVER_EMBEDDED", "1"),
        ("CUA_DRIVER_DISABLE_UNRESTRICTED", "1"),
    ]
    .iter()
    .map(|(k, v)| (k.to_string(), v.to_string()))
    .collect()
}

/// The macOS permissions the tool needs, as the driver reads them for the host app.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Grants {
    pub accessibility: bool,
    pub screen_recording: bool,
}

/// What a person reads when a permission is missing, in the app's language.
pub fn missing_text(grants: Grants) -> Option<String> {
    let place = earendel_i18n::pick("Impostazioni di Sistema › Privacy e sicurezza", "System Settings › Privacy & Security");
    match (grants.accessibility, grants.screen_recording) {
        (true, true) => None,
        (false, true) => Some(earendel_i18n::trf!("Per usare le app che costruisce, Arc ha bisogno del permesso Accessibilità per Earendel: {} › Accessibilità.", place)),
        (true, false) => Some(earendel_i18n::trf!("Per vedere le finestre delle app che costruisce, Arc ha bisogno del permesso Registrazione schermo per Earendel: {} › Registrazione schermo e audio di sistema. Senza, legge i controlli ma non fa screenshot.", place)),
        (false, false) => Some(earendel_i18n::trf!("Per vedere e usare le app che costruisce, Arc ha bisogno dei permessi Accessibilità e Registrazione schermo per Earendel: {}.", place)),
    }
}

/// What the model reads about a missing permission (English, as every tool result).
fn missing_for_model(grants: Grants) -> Option<String> {
    match (grants.accessibility, grants.screen_recording) {
        (true, true) => None,
        (false, true) => Some("Accessibility is not allowed for Earendel, so controls cannot be read or clicked; read returns a screenshot only (look at it with view_image). The person turns it on in System Settings › Privacy & Security › Accessibility.".into()),
        (true, false) => Some("Screen Recording is not allowed for Earendel, so there is no screenshot; controls and their text are read and clicked as usual.".into()),
        (false, false) => Some("Accessibility and Screen Recording are not allowed for Earendel: the window can be launched and listed, not read or used. The person turns them on in System Settings › Privacy & Security.".into()),
    }
}

/// The request for macOS's dialogs the host leaves in the driver's folder; the app (the Tauri shell,
/// `shell/app/src/permissions.rs`) takes it and asks. The host cannot ask itself: a helper with no
/// window, detached from the app, gets no dialog and no entry in the lists (tccd, 2026-12-10: «Service
/// kTCCServiceScreenCapture does not allow prompting; returning denied»).
pub const REQUEST_FILE: &str = "ask-permissions";

pub trait Permissions: Send {
    /// Ask for macOS's permission dialogs for what is missing.
    fn ask(&mut self, grants: Grants);
}

/// The app is asked to raise macOS's dialogs ([`REQUEST_FILE`]).
pub struct AppRequest(pub PathBuf);

impl Permissions for AppRequest {
    fn ask(&mut self, grants: Grants) {
        let missing: Vec<&str> = [(!grants.accessibility).then_some("accessibility"), (!grants.screen_recording).then_some("screen_recording")].into_iter().flatten().collect();
        let _ = std::fs::create_dir_all(self.0.parent().unwrap_or(Path::new(".")));
        let _ = std::fs::write(&self.0, format!("{}\n", missing.join(" ")));
    }
}

mod system {
    use super::Grants;
    #[link(name = "CoreGraphics", kind = "framework")]
    extern "C" {
        fn CGPreflightScreenCaptureAccess() -> bool;
    }
    #[link(name = "ApplicationServices", kind = "framework")]
    extern "C" {
        fn AXIsProcessTrusted() -> bool;
    }

    /// What this process (Earendel's) is allowed now, asking nothing.
    pub fn granted() -> Grants {
        // SAFETY: two read-only queries of macOS's permission database.
        unsafe { Grants { accessibility: AXIsProcessTrusted(), screen_recording: CGPreflightScreenCaptureAccess() } }
    }
}

/// The permissions Earendel has now, read without asking (the Capacità page).
pub fn granted() -> Grants {
    system::granted()
}

/// An app the job launched.
pub struct Launched {
    pub id: usize,
    pub group: i32,
    pub child: Child,
    pub command: String,
}

/// A window, numbered for the model: the launched apps' first, then the other apps'.
#[derive(Debug, Clone, PartialEq)]
pub struct Window {
    pub number: usize,
    pub pid: i32,
    pub window_id: i64,
    pub title: String,
    /// The app that owns it (cua-driver's app_name).
    pub app: String,
    pub width: i64,
    pub height: i64,
    /// Owned by an app this job launched (what a call naming no window acts on).
    pub launched: bool,
}

/// The tool's state for one job: its apps, the driver (started at the first call that needs it),
/// the last read and what the delivery lists.
pub struct Session {
    pub root: PathBuf,
    make_driver: Box<dyn FnMut() -> Result<Box<dyn Driver>, String> + Send>,
    driver: Option<Box<dyn Driver>>,
    permissions: Box<dyn Permissions>,
    grants: Option<Grants>,
    pub apps: Vec<Launched>,
    windows: Vec<Window>,
    /// The last read: its window and its controls.
    last: Option<(Window, Vec<Control>)>,
    truncated: bool,
    pub(crate) dispatched_button: Option<String>,
    previous_read: Option<(i32, i64, String)>,
    shots: usize,
    /// Every screenshot saved, project-relative, oldest first.
    pub screenshots: Vec<String>,
    /// The facts for the delivery, in the person's language.
    pub facts: Vec<String>,
}

impl std::fmt::Debug for Session {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Session").field("root", &self.root).field("apps", &self.apps.len()).field("screenshots", &self.screenshots).finish()
    }
}

/// Shared by the job's state (ToolState is Clone).
pub type Shared = Arc<Mutex<Session>>;

impl Session {
    pub fn new(root: PathBuf, make_driver: Box<dyn FnMut() -> Result<Box<dyn Driver>, String> + Send>, permissions: Box<dyn Permissions>) -> Session {
        Session { root, make_driver, driver: None, permissions, grants: None, apps: Vec::new(), windows: Vec::new(), last: None, truncated: false, dispatched_button: None, previous_read: None, shots: 0, screenshots: Vec::new(), facts: Vec::new() }
    }

    /// The sequence guard cannot establish uniqueness on a partial tree.
    /// Keep single actions available and offer sequences again on a full read.
    pub fn offered_tool(&self) -> Value {
        let mut schema = tool().clone();
        if self.last.is_some() && self.truncated {
            let properties = &mut schema["function"]["parameters"]["properties"];
            properties.as_object_mut().unwrap().remove("steps");
            properties["action"]["enum"].as_array_mut().unwrap().retain(|v| v != "sequence");
            properties["target"]["description"] = json!("Partial tree. Use the exact [number] of one control from this read and observe the result.");
        }
        schema
    }

    /// The app's own session: the bundled driver, its folder in Earendel's support folder.
    pub fn for_app(root: PathBuf) -> Option<Session> {
        let binary = driver_path()?;
        let home = earendel_i18n::support_dir().join("cua-driver");
        let request = home.join(REQUEST_FILE);
        Some(Session::new(root, Box::new(move || McpDriver::start(&binary, &home).map(|d| Box::new(d) as Box<dyn Driver>)), Box::new(AppRequest(request))))
    }

    fn groups(&self) -> Vec<i32> {
        self.apps.iter().map(|a| a.group).collect()
    }

    fn driver(&mut self) -> Result<&mut Box<dyn Driver>, String> {
        if self.driver.is_none() {
            self.driver = Some((self.make_driver)()?);
        }
        Ok(self.driver.as_mut().expect("driver"))
    }

    fn call(&mut self, tool: &str, arguments: Value) -> Result<Value, String> {
        let result = self.driver()?.call(tool, arguments)?;
        if result["isError"] == json!(true) {
            return Err(pycompat::text::head(&text_of(&result), 600).to_string());
        }
        Ok(result)
    }

    /// The permissions, read once per job; the app asked for macOS's dialogs for what is missing, once
    /// per job (the driver's own check would raise them on every call without `prompt: false`).
    fn grants(&mut self) -> Result<Grants, String> {
        if let Some(g) = self.grants {
            return Ok(g);
        }
        let result = self.call("check_permissions", json!({"prompt": false}))?;
        let s = &result["structuredContent"];
        let grants = Grants { accessibility: s["accessibility"] == json!(true), screen_recording: s["screen_recording"] == json!(true) };
        if grants != (Grants { accessibility: true, screen_recording: true }) {
            // Every job that needs the tool while a permission is missing (founder 2026-12-10).
            self.permissions.ask(grants);
            if let Some(text) = missing_text(grants) {
                self.fact(text);
            }
        }
        self.grants = Some(grants);
        Ok(grants)
    }

    fn fact(&mut self, text: String) {
        if !self.facts.contains(&text) && self.facts.len() < FACTS_PER_JOB {
            self.facts.push(text);
        }
    }

    /// `use_app` with its arguments: the answer the model reads.
    pub fn act(&mut self, arguments: &Value) -> Value {
        self.act_until(arguments, &|| false)
    }

    pub(crate) fn act_until(&mut self, arguments: &Value, stopped: &dyn Fn() -> bool) -> Value {
        let arg = |k: &str| arguments[k].as_str().unwrap_or("").trim().to_string();
        let action = arg("action");
        if action != "read" { self.previous_read = None; }
        let outcome = match action.as_str() {
            "sequence" => self.sequence(arguments, stopped),
            _ if arguments.get("steps").is_some() => Err("Only sequence takes steps.".into()),
            "launch" => self.launch(&arg("command")),
            "windows" => self.list(true).map(|w| json!({"ok": true, "windows": w})),
            "read" => self.read(&arg("window")),
            "click" => self.press(&arg("window"), &arg("target")),
            "type" => self.write(&arg("window"), &arg("target"), &arguments["text"]),
            "menu" => self.menu(&arg("window"), &arg("path")),
            "screen" => self.screen(),
            "close" => {
                let n = self.close();
                Ok(json!({"ok": true, "closed": n}))
            }
            _ => Err("action is one of launch, windows, read, click, type, menu, screen, sequence, close.".into()),
        };
        outcome.unwrap_or_else(|detail| json!({"ok": false, "reason": "app_use_failed", "detail": detail}))
    }

    /// The command line the host runs for `command`: a project `.app` bundle runs its executable
    /// directly; anything else runs in /bin/sh in the project folder. `open` is refused: what it
    /// starts is not the job's, so it would not end with the job.
    pub fn program(root: &Path, command: &str) -> Result<(PathBuf, Vec<String>), String> {
        let command = command.trim();
        if command.is_empty() {
            return Err("launch needs `command`: the project's .app, an executable, or the command that starts the app.".into());
        }
        if crate::developer_tools::opens_on_screen(command) {
            return Err("launch starts the app itself, so it ends with the job: give the .app path or the command that runs it, without open.".into());
        }
        if earendel_sandbox::command_risk::outside_project(command, root) {
            return Err(crate::developer_tools::PROJECT_PATH_NOTE.into());
        }
        let bare = command.trim_matches(|c| c == '"' || c == '\'').trim_end_matches('/');
        if bare.ends_with(".app") {
            let bundle = if Path::new(bare).is_absolute() { PathBuf::from(bare) } else { root.join(bare) };
            let plist = bundle.join("Contents/Info.plist");
            let out = earendel_child::command("/usr/bin/plutil").args(["-extract", "CFBundleExecutable", "raw", "-o", "-"]).arg(&plist).stderr(Stdio::null()).output();
            let name = out.ok().filter(|o| o.status.success()).map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string()).filter(|n| !n.is_empty());
            let Some(name) = name else {
                return Err(format!("{bare} is not an app bundle with Contents/Info.plist and CFBundleExecutable."));
            };
            let program = bundle.join("Contents/MacOS").join(name);
            if !program.is_file() {
                return Err(format!("{} does not exist: build the app first.", program.display()));
            }
            return Ok((program, Vec::new()));
        }
        Ok((PathBuf::from("/bin/sh"), vec!["-c".into(), command.to_string()]))
    }

    fn launch(&mut self, command: &str) -> Result<Value, String> {
        let (program, args) = Session::program(&self.root, command)?;
        self.launch_program(command, program, args, false)
    }

    /// The chat can open a named native executable in the chosen project.
    /// No model-provided string, shell, PATH search, or user profile.
    pub fn launch_named(&mut self, executable: &Path) -> Result<Value, String> {
        if !self.apps.is_empty() || !executable.is_absolute() || executable.is_symlink() || !usable_driver(executable) {
            return Err("The requested application is unavailable.".to_string());
        }
        let name = executable.file_name().unwrap_or_default().to_string_lossy();
        self.launch_program(&name, executable.to_owned(), Vec::new(), true)
    }

    fn launch_program(&mut self, command: &str, program: PathBuf, args: Vec<String>, isolated: bool) -> Result<Value, String> {
        let dir = self.root.join(PROJECT_DIR);
        std::fs::create_dir_all(&dir).map_err(|e| format!("{PROJECT_DIR}: {e}"))?;
        let id = self.apps.len() + 1;
        let log_name = format!("{PROJECT_DIR}/app-{id}.log");
        let log = std::fs::File::create(self.root.join(&log_name)).map_err(|e| format!("{log_name}: {e}"))?;
        let err = log.try_clone().map_err(|e| e.to_string())?;
        let mut launch = earendel_child::command(&program);
        launch.env_clear();
        if isolated {
            launch.envs(driver_env(&self.root)).env("CFFIXED_USER_HOME", &self.root);
        } else {
            launch.envs(earendel_sandbox::terminal::open_environment());
        }
        let mut child = launch
            .args(&args)
            .current_dir(&self.root)
            .stdin(Stdio::null())
            .stdout(Stdio::from(log))
            .stderr(Stdio::from(err))
            .process_group(0)
            .spawn()
            .map_err(|e| format!("could not start {}: {e}", program.display()))?;
        let group = child.id() as i32;
        let until = Instant::now() + LAUNCH_WAIT;
        // A command that fails at once (a missing module) ends before its first window could show.
        std::thread::sleep(Duration::from_millis(300));
        loop {
            if let Ok(Some(status)) = child.try_wait() {
                let output = std::fs::read_to_string(self.root.join(&log_name)).unwrap_or_default();
                return Err(format!("the app ended before showing a window ({status}); its output ({log_name}):\n{}", pycompat::text::tail(&output, 1500)));
            }
            self.apps.push(Launched { id, group, child, command: command.to_string() });
            match self.list(false) {
                Ok(list) if !list.is_empty() => {
                    let title = self.windows.first().map(|w| w.title.clone()).unwrap_or_default();
                    // Without Screen Recording macOS lists the window with no title (live 2026-12-10).
                    let shown = pycompat::text::head(command, 80);
                    self.fact(if title.trim().is_empty() {
                        earendel_i18n::trf!("Arc ha aperto l’app con `{}`: si è aperta una finestra.", shown)
                    } else {
                        earendel_i18n::trf!("Arc ha aperto l’app con `{}`: finestra «{}».", shown, title)
                    });
                    let mut out = json!({"ok": true, "app": id, "windows": list, "output": log_name});
                    if let Some(text) = self.grants().ok().and_then(missing_for_model) {
                        out["permissions"] = json!(text);
                    }
                    return Ok(out);
                }
                Err(e) => return Err(e),
                Ok(_) => {}
            }
            let launched = self.apps.pop().expect("launched");
            child = launched.child;
            if Instant::now() >= until {
                self.apps.push(Launched { id, group, child, command: command.to_string() });
                return Ok(json!({"ok": false, "reason": "no_window", "app": id, "output": log_name,
                    "detail": format!("The app runs but showed no window in {}s. Read its output, or try windows again.", LAUNCH_WAIT.as_secs())}));
            }
            std::thread::sleep(Duration::from_millis(400));
        }
    }

    /// The windows, numbered from 1: the launched apps' first (on screen, else titled), then, with
    /// `others`, every other app's normal window on screen.
    fn list(&mut self, others: bool) -> Result<Vec<Value>, String> {
        let groups = self.groups();
        if groups.is_empty() && !others {
            return Err("No app launched in this job: use action launch first.".into());
        }
        let mut found = Vec::new();
        for pid in members(&groups) {
            let result = self.call("list_windows", json!({"pid": pid}))?;
            for w in result["structuredContent"]["windows"].as_array().into_iter().flatten() {
                let owner = w["pid"].as_i64().unwrap_or(0) as i32;
                if launched_by(owner, &groups) && w["layer"].as_i64().unwrap_or(0) == 0 {
                    found.push(w.clone());
                }
            }
        }
        let on_screen: Vec<Value> = found.iter().filter(|w| w["is_on_screen"] == json!(true)).cloned().collect();
        let mut chosen: Vec<(Value, bool)> = if on_screen.is_empty() {
            found.into_iter().filter(|w| w["title"].as_str().is_some_and(|t| !t.is_empty())).map(|w| (w, true)).collect()
        } else {
            on_screen.into_iter().map(|w| (w, true)).collect()
        };
        if others {
            let result = self.call("list_windows", json!({}))?;
            for w in result["structuredContent"]["windows"].as_array().into_iter().flatten() {
                let owner = w["pid"].as_i64().unwrap_or(0) as i32;
                let normal = w["layer"].as_i64().unwrap_or(0) == 0 && w["is_on_screen"] == json!(true);
                let known = chosen.iter().any(|(c, _)| c["window_id"] == w["window_id"]);
                if normal && !known && !launched_by(owner, &groups) {
                    chosen.push((w.clone(), false));
                }
            }
        }
        self.windows = chosen
            .iter()
            .enumerate()
            .map(|(i, (w, launched))| Window {
                number: i + 1,
                pid: w["pid"].as_i64().unwrap_or(0) as i32,
                window_id: w["window_id"].as_i64().unwrap_or(0),
                title: w["title"].as_str().unwrap_or("").to_string(),
                app: w["app_name"].as_str().unwrap_or("").to_string(),
                width: w["bounds"]["width"].as_f64().unwrap_or(0.0) as i64,
                height: w["bounds"]["height"].as_f64().unwrap_or(0.0) as i64,
                launched: *launched,
            })
            .collect();
        Ok(self
            .windows
            .iter()
            .map(|w| {
                let mut row = json!({"window": w.number, "title": w.title, "size": format!("{}x{}", w.width, w.height)});
                if !w.launched {
                    row["app"] = json!(w.app);
                }
                row
            })
            .collect())
    }

    fn window(&mut self, named: &str) -> Result<Window, String> {
        let wanted = named.trim();
        // A number refers to the list the caller saw. A new list could silently
        // assign it to another app if the launched window closed or moved.
        if wanted.is_empty() && self.windows.is_empty() {
            self.list(false)?;
        } else if !wanted.is_empty() && wanted.parse::<usize>().is_err()
            && !self.windows.iter().any(|w| !w.launched || w.title.eq_ignore_ascii_case(wanted)) {
            self.list(true)?;
        }
        let found = if wanted.is_empty() {
            self.windows.iter().find(|w| w.launched)
        } else if let Ok(n) = wanted.parse::<usize>() {
            self.windows.iter().find(|w| w.number == n)
        } else {
            let lower = wanted.to_lowercase();
            let exact = self.windows.iter().any(|w| w.title.to_lowercase() == lower);
            let mut candidates = self.windows.iter().filter(|w| {
                if exact { w.title.to_lowercase() == lower }
                else { w.title.to_lowercase().contains(&lower) || w.app.to_lowercase() == lower }
            });
            let first = candidates.next();
            if candidates.next().is_some() {
                return Err("Several windows match. Choose one by number from the window list.".into());
            }
            first
        };
        let window = found.cloned().ok_or_else(|| {
            if wanted.is_empty() {
                "No window of an app launched in this job: name one from windows, or launch the app.".to_string()
            } else {
                format!("No window \u{201c}{wanted}\u{201d}: call windows.")
            }
        })?;
        if !alive(window.pid) {
            return Err("That window's app is no longer running: launch it again or call windows.".into());
        }
        Ok(window)
    }

    /// Where a window is, for the facts: «Counter», or «Notes» of TextEdit for another app's.
    fn place(window: &Window) -> String {
        if window.launched || window.app.is_empty() {
            format!("{}{}{}", earendel_i18n::pick("\u{ab}", "\u{201c}"), window.title, earendel_i18n::pick("\u{bb}", "\u{201d}"))
        } else {
            earendel_i18n::trf!("«{}» di {}", window.title, window.app)
        }
    }

    /// Reads `window`: its tree (window and menu bar), its controls and, when allowed, a screenshot
    /// saved in the project.
    fn read(&mut self, named: &str) -> Result<Value, String> {
        // A repeated snapshot says nothing about pixels, hidden controls or
        // navigation. Keep the fresh read, never perform an action on its behalf.
        let previous = self.previous_read.take();
        let window = self.window(named)?;
        let mut out = self.read_window(window.clone(), true)?;
        if let Some(tree) = out["controls"].as_str().filter(|s| !s.trim().is_empty()) {
            let current = (window.pid, window.window_id, tree.to_owned());
            if previous.as_ref() == Some(&current) {
                out["unchanged_controls"] = json!(true);
                out["detail"] = json!("The same controls were returned by two consecutive reads. Use this snapshot to choose a different action or answer if the task is complete.");
            }
            self.previous_read = Some(current);
        }
        Ok(out)
    }

    fn read_window(&mut self, window: Window, capture: bool) -> Result<Value, String> {
        let grants = self.grants()?;
        let mut out = json!({"ok": true, "window": window.title, "app_window": window.number});
        if !window.launched {
            out["app"] = json!(window.app);
        }
        if grants.accessibility {
            self.last = None;
            let result = self.call("get_window_state", json!({"pid": window.pid, "window_id": window.window_id, "include_screenshot": capture && grants.screen_recording}))?;
            let state = &result["structuredContent"];
            if state["pid"] != window.pid || state["window_id"] != window.window_id {
                return Err("The driver returned a different window. Read the windows again.".into());
            }
            let markdown = result["structuredContent"]["tree_markdown"].as_str().map(str::to_string).unwrap_or_else(|| text_of(&result));
            let tree = window_tree(&markdown);
            let snapshot = result["structuredContent"]["snapshot_id"].as_str().unwrap_or("").to_string();
            let controls = controls(&tree, &snapshot);
            if let Some(path) = image_of(&result).filter(|_| capture && grants.screen_recording).and_then(|(data, ext)| self.save_shot(&data, ext)) {
                out["screenshot"] = json!(path);
            }
            out["controls"] = json!(tree);
            self.truncated = tree.ends_with(&format!("… (cut at {TREE_CHARS} characters)"));
            self.last = Some((window.clone(), controls));
        } else if grants.screen_recording {
            // Hermes's fallback, the other way round: the picture without the tree.
            let (w, h) = (window.width * 2, window.height * 2);
            let result = self.call("zoom", json!({"pid": window.pid, "window_id": window.window_id, "x1": 0, "y1": 0, "x2": w, "y2": h}))?;
            if let Some(path) = image_of(&result).and_then(|(data, ext)| self.save_shot(&data, ext)) {
                out["screenshot"] = json!(path);
            }
        }
        if !window.launched {
            let fact = earendel_i18n::trf!("Arc ha letto la finestra {}.", Session::place(&window));
            self.fact(fact);
        }
        if let Some(text) = missing_for_model(grants) {
            out["permissions"] = json!(text);
        }
        Ok(out)
    }

    fn save_shot(&mut self, data: &[u8], extension: &str) -> Option<String> {
        self.shots += 1;
        let relative = format!("{PROJECT_DIR}/{:02}.{extension}", self.shots);
        std::fs::create_dir_all(self.root.join(PROJECT_DIR)).ok()?;
        std::fs::write(self.root.join(&relative), data).ok()?;
        self.screenshots.push(relative.clone());
        Some(relative)
    }

    /// One numbered row can represent different buttons on successive pages.
    /// Key repeats by the unique button in the current job window. No driver
    /// calls here. The original arguments still go through normal dispatch.
    pub(crate) fn button_identity(&self, named: &str, target: &str) -> Option<String> {
        let (window, controls) = self.last.as_ref()?;
        let named = named.trim();
        let same = if named.is_empty() {
            self.windows.iter().find(|w| w.launched)
        } else {
            let number = named.parse::<usize>().ok()?;
            self.windows.iter().find(|w| w.number == number)
        };
        if !window.launched || same != Some(window) {
            return None;
        }
        let button = pick_control(controls, target).ok()?;
        let label = button.label.trim();
        if button.role != "AXButton" || label.is_empty() || pick_control(controls, label).ok()? != button {
            return None;
        }
        Some(json!(["button", window.pid, window.window_id, label.to_lowercase()]).to_string())
    }

    /// The control `target` names in `window`'s last read (read first when there is none).
    fn control(&mut self, named: &str, target: &str) -> Result<(Window, Control), String> {
        let window = self.window(named)?;
        if !self.grants()?.accessibility {
            return Err(missing_for_model(self.grants()?).unwrap_or_default());
        }
        let fresh = self.last.as_ref().is_some_and(|(w, _)| w.pid == window.pid && w.window_id == window.window_id);
        if !fresh {
            self.read_window(window, true)?;
        }
        let (window, controls) = self.last.clone().ok_or("The window could not be read.")?;
        let control = pick_control(&controls, target)?.clone();
        Ok((window, control))
    }

    /// `tool` on the control `target` names. Every read makes the previous element tokens stale
    /// (cua-driver 0.73): a label is looked up again in a new read once; a number is not, because
    /// the new read may number the rows differently.
    fn on_control(&mut self, named: &str, target: &str, tool: &str, extra: Value) -> Result<(Window, Control), String> {
        let (window, control) = self.control(named, target)?;
        // The first click after launch may have resolved its button by doing
        // its own read. Remember that identity before the page changes.
        if tool == "click" {
            self.dispatched_button = self.button_identity(named, target);
        }
        let mut arguments = json!({"pid": window.pid, "element_token": control.token});
        for (k, v) in extra.as_object().into_iter().flatten() {
            arguments[k] = v.clone();
        }
        match self.call(tool, arguments.clone()) {
            Ok(_) => Ok((window, control)),
            Err(e) if e.starts_with("element_token is stale") => {
                let by_number = target.trim().trim_start_matches('[').trim_end_matches(']').trim().parse::<i64>().is_ok();
                if by_number {
                    let read = self.read_window(window, true)?;
                    return Err(format!("The window changed since that read; here it is again, name the control anew:\n{}", read["controls"].as_str().unwrap_or("")));
                }
                self.read_window(window.clone(), true)?;
                let (_, rows) = self.last.as_ref().ok_or("The window could not be read.")?;
                let refreshed = pick_control(rows, target)?.clone();
                if refreshed.role != control.role || refreshed.label != control.label || (control.label.is_empty() && refreshed.value != control.value) {
                    return Err("The control changed. Inspect the window before acting again.".into());
                }
                let control = refreshed;
                arguments["element_token"] = json!(control.token);
                self.call(tool, arguments)?;
                Ok((window, control))
            }
            Err(e) => Err(e),
        }
    }

    /// On a window replacement the driver can echo both requested IDs even
    /// after the old window has closed. Empty output cannot confirm the effect.
    fn read_after_input(&mut self, window: &Window) -> Result<Value, String> {
        let read = self.read_window(window.clone(), true)?;
        if read["controls"].as_str().unwrap_or("").trim().is_empty() {
            self.last = None;
            if read["screenshot"].is_null() {
                return Err("The previous window returned no controls or image.".into());
            }
            // A canvas can legitimately have no accessibility tree. Check that
            // this particular window still exists without listing other apps.
            let result = self.call("list_windows", json!({"pid":window.pid}))?;
            if !result["structuredContent"]["windows"].as_array().into_iter().flatten()
                .any(|w| w["pid"] == window.pid && w["window_id"] == window.window_id && w["is_on_screen"] == true) {
                return Err("The previous window is no longer visible.".into());
            }
        }
        Ok(read)
    }

    fn after(&mut self, window: &Window, done: Value, fact: String) -> Result<Value, String> {
        std::thread::sleep(SETTLE);
        let mut out = done;
        match self.read_after_input(window) {
            Ok(read) => {
                for key in ["controls", "screenshot", "permissions"] {
                    if !read[key].is_null() {
                        out[key] = read[key].clone();
                    }
                }
                let shown = visible_text(read["controls"].as_str().unwrap_or(""));
                let tail = if shown.is_empty() { String::new() } else { earendel_i18n::trf!("; poi la finestra mostrava: {}", pycompat::text::head(&shown, 160)) };
                self.fact(format!("{fact}{tail}."));
            }
            Err(e) => {
                // The driver acknowledged the input. Its effect is unknown and
                // repeating it could apply it twice, even if the old window is gone.
                out["ok"] = json!(false);
                out["reason"] = json!("app_use_failed");
                out["sent"] = json!(true);
                out["uncertain"] = json!(true);
                out["detail"] = json!(format!("Input sent, effect unknown. Inspect the windows before any further input. Do not repeat the action blindly. {e}"));
                out["read_after"] = json!(e);
                let missing = earendel_i18n::pick("Non è stato possibile rileggere la finestra.", "The window could not be read again.");
                self.fact(format!("{fact}. {missing}"));
            }
        }
        Ok(out)
    }

    fn press(&mut self, named: &str, target: &str) -> Result<Value, String> {
        let (window, control) = self.on_control(named, target, "click", json!({}))?;
        let fact = earendel_i18n::trf!("Arc ha premuto {} in {}", control.name(), Session::place(&window));
        self.after(&window, json!({"ok": true, "clicked": control.name()}), fact)
    }

    fn write(&mut self, named: &str, target: &str, text: &Value) -> Result<Value, String> {
        let Some(text) = text.as_str() else {
            return Err("type needs `text`.".into());
        };
        let (window, control) = self.on_control(named, target, "type_text", json!({"text": text}))?;
        let fact = earendel_i18n::trf!("Arc ha scritto «{}» in {} di {}", pycompat::text::head(text, 60), control.name(), Session::place(&window));
        let mut out = self.after(&window, json!({"ok": true, "typed_into": control.name()}), fact)?;
        // A successful insertion may append to the existing contents. Only compare
        // a single-line field on the fresh snapshot. Never echo another value.
        if out["ok"] != true || control.role != "AXTextField" { return Ok(out); }
        let Some((_, fields)) = self.last.as_ref().filter(|(w, _)| w == &window) else { return Ok(out) };
        let mut same = fields.iter().filter(|f| f.role == control.role && f.label == control.label);
        let Some(field) = same.next().filter(|f| f.index == control.index) else { return Ok(out) };
        if same.next().is_some() { return Ok(out); }
        if field.value.is_empty() {
            out["detail"] = json!("The field has no visible value after typing. Inspect it before submitting or entering text again.");
        } else {
            out["field_matches_text"] = json!(field.value == text);
            if field.value != text {
                out["detail"] = json!("The field shows a different value. Type inserts at the caret. Inspect the result and use a dedicated control instead of repeating input.");
            }
        }
        Ok(out)
    }

    /// Runs the menu item at `path` («File > Save») of `window`'s app.
    fn menu(&mut self, named: &str, path: &str) -> Result<Value, String> {
        let parts: Vec<String> = path.split(['>', '›']).map(|p| p.trim().to_string()).filter(|p| !p.is_empty()).collect();
        if parts.is_empty() {
            return Err("menu needs `path`, e.g. File > Save.".into());
        }
        let window = self.window(named)?;
        if !self.grants()?.accessibility {
            return Err(missing_for_model(self.grants()?).unwrap_or_default());
        }
        let result = self.call("invoke_menu", json!({"pid": window.pid, "path": parts}))?;
        let said = pycompat::text::head(&text_of(&result), 300).to_string();
        let fact = earendel_i18n::trf!("Arc ha scelto il menu {} in {}", parts.join(" › "), Session::place(&window));
        self.after(&window, json!({"ok": true, "menu": parts.join(" > "), "driver": said}), fact)
    }

    /// A picture of the whole screen, as Hermes takes with screencapture.
    fn screen(&mut self) -> Result<Value, String> {
        let grants = self.grants()?;
        if !grants.screen_recording {
            return Err(missing_for_model(grants).unwrap_or_default());
        }
        let result = self.call("get_desktop_state", json!({}))?;
        let path = image_of(&result).and_then(|(data, ext)| self.save_shot(&data, ext)).ok_or("The screen could not be photographed.")?;
        self.fact(earendel_i18n::trf!("Arc ha fotografato lo schermo intero ({}).", path));
        Ok(json!({"ok": true, "screenshot": path, "detail": "Look at it with view_image when offered."}))
    }

    /// Ends every launched app (its whole process group): at close and at the end of the job. The
    /// person's other apps are never ended.
    pub fn close(&mut self) -> usize {
        let apps = std::mem::take(&mut self.apps);
        for app in &apps {
            // SAFETY: a signal to the group the host made for this app.
            unsafe { libc::kill(-app.group, libc::SIGTERM) };
        }
        let until = Instant::now() + Duration::from_secs(3);
        let mut apps = apps;
        while Instant::now() < until && apps.iter_mut().any(|a| matches!(a.child.try_wait(), Ok(None))) {
            std::thread::sleep(Duration::from_millis(100));
        }
        for app in apps.iter_mut() {
            if matches!(app.child.try_wait(), Ok(None)) {
                unsafe { libc::kill(-app.group, libc::SIGKILL) };
            }
            let _ = app.child.wait();
        }
        self.windows.clear();
        self.last = None;
        apps.len()
    }

    /// The step line of a call, for the person (the card's grey line).
    pub fn step_text(arguments: &Value, result: &Value) -> String {
        let t = earendel_i18n::pick;
        let arg = |k: &str| arguments[k].as_str().unwrap_or("").trim().to_string();
        let mut line = match arg("action").as_str() {
            "launch" => format!("{} `{}`", t("apre l\u{2019}app", "opens the app"), pycompat::text::head(&arg("command"), 80)),
            "windows" => t("guarda le finestre aperte", "lists the open windows").to_string(),
            "sequence" => format!("{} {}", t("passi nella finestra completati:", "window steps completed:"), result["completed"].as_u64().unwrap_or(0)),
            "read" => match result["app"].as_str() {
                Some(app) => format!("{} {app}", t("legge una finestra di", "reads a window of")),
                None => t("legge la finestra dell\u{2019}app", "reads the app's window").to_string(),
            },
            "click" => format!("{} {}", t("preme", "clicks"), result["clicked"].as_str().map(str::to_string).unwrap_or_else(|| arg("target"))),
            "type" => format!("{} \u{201c}{}\u{201d}", t("scrive", "types"), pycompat::text::head(&arg("text"), 40)),
            "menu" => format!("{} {}", t("sceglie il menu", "chooses the menu"), arg("path")),
            "screen" => t("fotografa lo schermo", "photographs the screen").to_string(),
            "close" => t("chiude l\u{2019}app", "closes the app").to_string(),
            other => other.to_string(),
        };
        let shown = visible_text(result["controls"].as_str().unwrap_or(""));
        if !shown.is_empty() {
            line.push_str(&format!(" \u{b7} {} {}", t("la finestra mostra:", "the window shows:"), pycompat::text::head(&shown, 120)));
        }
        line
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        self.close();
    }
}

/// The words a window shows, from its kept tree: the static texts and the fields' values, in order.
pub fn visible_text(tree: &str) -> String {
    let mut words: Vec<String> = Vec::new();
    for line in tree.lines() {
        let line = line.trim_start().trim_start_matches("- ");
        let is_text = line.contains("AXStaticText") || line.contains("AXTextField") || line.contains("AXTextArea");
        if !is_text {
            continue;
        }
        if let Some(at) = line.find("= \"") {
            if let Some((value, _)) = quoted(&line[at + 2..]) {
                let value = value.trim();
                if !value.is_empty() && !words.iter().any(|w| w == value) {
                    words.push(value.to_string());
                }
            }
        }
    }
    words.join(" | ")
}

#[cfg(test)]
pub(crate) mod fake;
#[cfg(test)]
mod tests;
