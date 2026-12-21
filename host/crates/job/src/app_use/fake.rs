//! A cua-driver that answers from memory, for the tests of use_app and of the jobs that call it.
use super::*;
use std::sync::atomic::{AtomicUsize, Ordering};

/// A tiny PNG (1x1), as the driver would send a window's screenshot.
pub const PIXEL: &str = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==";

#[derive(Default)]
pub struct Seen {
    pub calls: Vec<(String, Value)>,
    pub count: i64,
    /// The last read's snapshot number: older element tokens are stale, as in cua-driver 0.73.
    pub snapshot: i64,
    /// The next click is refused as stale once (the window was read again in between).
    pub stale_once: bool,
    pub delayed_reads: usize,
    pub unreadable_once: bool,
    pub lost_ack: bool,
    pub wrong_window: bool,
    pub empty_after_click: bool,
    pub duplicate: bool,
    /// The app's window lists with no title, as macOS shows it without Screen Recording.
    pub untitled: bool,
    pub typed: String,
    pub append_input: bool,
    pub drop_input: bool,
}

/// What cua-driver 0.73.7 answers (shapes recorded live 2026-12-10), for a window «Counter» owned by
/// the launched app and a window of another app («Mail», the host's own pid) on the Mac.
pub struct FakeDriver {
    pub seen: Arc<Mutex<Seen>>,
    pub grants: Grants,
    pub stranger: i32,
}

impl Driver for FakeDriver {
    fn call(&mut self, tool: &str, arguments: Value) -> Result<Value, String> {
        let mut seen = self.seen.lock().unwrap();
        seen.calls.push((tool.to_string(), arguments.clone()));
        let pid = arguments["pid"].as_i64().unwrap_or(0);
        let stale = |seen: &Seen| json!({"isError": true, "content": [{"type": "text", "text": format!("element_token is stale; call get_window_state again to refresh; current snapshots for pid {pid}: s{:08} (window 7)", seen.snapshot)}]});
        let current = |seen: &Seen, n: i64| arguments["element_token"] == json!(format!("s{:08}:{n}", seen.snapshot));
        Ok(match tool {
            "check_permissions" => json!({"content": [], "structuredContent": {"accessibility": self.grants.accessibility, "screen_recording": self.grants.screen_recording, "source": {"embedded": true}}}),
            "list_windows" if arguments.get("pid").is_some() => json!({"structuredContent": {"windows": [
                {"pid": pid, "app_name": "counter", "window_id": 7, "title": if seen.untitled { "" } else { "Counter" }, "layer": 0, "is_on_screen": true, "bounds": {"width": 320.0, "height": 192.0}},
                {"pid": pid, "app_name": "counter", "window_id": 8, "title": "", "layer": 0, "is_on_screen": false, "bounds": {"width": 500.0, "height": 500.0}}]}}),
            "list_windows" => json!({"structuredContent": {"windows": [
                {"pid": self.stranger, "app_name": "Mail", "window_id": 9, "title": "Inbox", "layer": 0, "is_on_screen": true, "bounds": {"width": 900.0, "height": 700.0}},
                {"pid": self.stranger, "app_name": "Dock", "window_id": 10, "title": "", "layer": 20, "is_on_screen": true, "bounds": {"width": 2056.0, "height": 80.0}}]}}),
            "get_window_state" => {
                seen.snapshot += 1;
                if std::mem::take(&mut seen.unreadable_once) {
                    return Err("AXErrorCannotComplete".into());
                }
                let snap = format!("s{:08}", seen.snapshot);
                let (count, typed) = (seen.count, seen.typed.clone());
                let rows = if arguments["window_id"] == json!(9) {
                    "- [0] AXWindow \"Inbox\" [actions=[raise]]\n  - AXStaticText = \"3 unread\"\n- [1] AXMenuBar [actions=[cancel]] (menus collapsed: closed menus are not read; run an item with invoke_menu path, which lists a level's items when a segment is not found)\n  - [2] AXMenuBarItem \"Mailbox\" [actions=[cancel,press,pick]]".to_string()
                } else {
                    format!("- [0] AXWindow \"Counter\" [actions=[raise]]\n  - AXStaticText = \"Count: {count}\"\n  - [1] AXButton \"Add one\" [actions=[press]]\n  - [2] AXTextField = \"{typed}\" [actions=[confirm]]\n  - [3] AXButton [enabled=false actions=[press]]\n- [4] AXMenuBar [actions=[cancel]] (menus collapsed: closed menus are not read; run an item with invoke_menu path, which lists a level's items when a segment is not found)\n  - [5] AXMenuBarItem \"Apple\" [actions=[cancel,press,pick]]\n  - [6] AXMenuBarItem \"Edit\" [actions=[cancel,press,pick]]")
                };
                let rows = if seen.duplicate {
                    format!("{rows}\n  - [7] AXButton \"Add one\" [actions=[press]]")
                } else if seen.delayed_reads > 0 {
                    seen.delayed_reads -= 1;
                    rows.replace("Add one", "Add one later")
                } else { rows };
                let tree = format!("window_id=7 pid={pid} size=640x384 elements=7 snapshot_id={snap} ui_tree_revision=1\nelement_token for row [N] = {snap}:N (row [1] is \"{snap}:1\")\n\n{rows}\n");
                let tree = if seen.empty_after_click && count > 0 { String::new() } else { tree };
                let mut content = vec![json!({"type": "text", "text": tree})];
                if arguments["include_screenshot"] == json!(true) {
                    content.insert(0, json!({"type": "image", "mimeType": "image/png", "data": PIXEL}));
                }
                let id = if seen.wrong_window { json!(9) } else { arguments["window_id"].clone() };
                json!({"content": content, "structuredContent": {"snapshot_id": snap, "tree_markdown": tree, "window_id": id, "pid": pid}})
            }
            "zoom" => json!({"content": [{"type": "image", "mimeType": "image/jpeg", "data": PIXEL}]}),
            "get_desktop_state" => json!({"content": [{"type": "text", "text": "desktop screenshot 1366x883 px"}, {"type": "image", "mimeType": "image/png", "data": PIXEL}]}),
            "click" => {
                if seen.stale_once {
                    seen.stale_once = false;
                    seen.snapshot += 1;
                    return Ok(stale(&seen));
                }
                if !current(&seen, 1) && !current(&seen, 3) {
                    return Ok(stale(&seen));
                }
                if current(&seen, 1) {
                    seen.count += 1;
                }
                if seen.lost_ack {
                    return Err("stale connection after send".into());
                }
                json!({"content": [{"type": "text", "text": "Sent, effect not verified: Performed AXPress"}]})
            }
            "type_text" => {
                if !current(&seen, 2) {
                    return Ok(stale(&seen));
                }
                if !seen.append_input { seen.typed.clear(); }
                if !seen.drop_input { seen.typed.push_str(arguments["text"].as_str().unwrap_or("")); }
                json!({"content": [{"type": "text", "text": "Inserted"}]})
            }
            "invoke_menu" => json!({"content": [{"type": "text", "text": "Invoked Edit > Select All through accessibility with the app in the background (not activated)"}]}),
            other => return Err(format!("unexpected {other}")),
        })
    }
}

pub struct CountedAsk(pub Arc<AtomicUsize>);

impl Permissions for CountedAsk {
    fn ask(&mut self, _grants: Grants) {
        self.0.fetch_add(1, Ordering::SeqCst);
    }
}

pub fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("earendel-app-use-{name}-{}-{}", std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

pub fn session(root: &Path, grants: Grants, asks: Arc<AtomicUsize>) -> (Session, Arc<Mutex<Seen>>) {
    let seen = Arc::new(Mutex::new(Seen::default()));
    let shared = seen.clone();
    let stranger = std::process::id() as i32;
    let make = Box::new(move || Ok(Box::new(FakeDriver { seen: shared.clone(), grants, stranger }) as Box<dyn Driver>));
    (Session::new(root.to_path_buf(), make, Box::new(CountedAsk(asks))), seen)
}

