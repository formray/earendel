//! The direct embedded driver has no AppKit event loop. Let the signed,
//! nonactivating helper identify a resolved input or a real page read.
//! No window text, typed values or screenshots cross this pipe.
use super::*;
use std::collections::HashMap;

#[derive(Default)]
struct Targets {
    pid: i64,
    window: i64,
    frames: HashMap<String, [f64; 4]>,
}

fn valid_frame(f: [f64; 4]) -> bool {
    f.iter().all(|n| n.is_finite() && n.abs() < 100_000.) && f[2] > 0. && f[3] > 0.
}

fn frame(v: &Value) -> Option<[f64; 4]> {
    let a = |key: &str, part: &str, index: usize| {
        v.get(key)
            .or_else(|| v[part].get(key))
            .or_else(|| v.get(index))?
            .as_f64()
    };
    let f = [
        a("x", "origin", 0)?,
        a("y", "origin", 1)?,
        v.get("w")
            .and_then(Value::as_f64)
            .or_else(|| a("width", "size", 2))?,
        v.get("h")
            .and_then(Value::as_f64)
            .or_else(|| a("height", "size", 3))?,
    ];
    valid_frame(f).then_some(f)
}

enum Space {
    // Global top-left coordinates in macOS points, already bound to this window.
    Window(i64),
    // An app-mode document viewport, in CSS pixels. Resolve at display time.
    Browser([f64; 2]),
}

fn geometry_event(pid: i64, space: Space, rect: [f64; 4], action: &str) -> Option<Value> {
    if !(2..=i32::MAX as i64).contains(&pid)
        || !valid_frame(rect)
        || !matches!(action, "click" | "type" | "read")
    {
        return None;
    }
    let [x, y, width, height] = rect;
    let mut event = json!({"pid":pid,"action":action,"x":x,"y":y,"width":width,"height":height});
    match space {
        Space::Window(id) if (1..=u32::MAX as i64).contains(&id) => event["window_id"] = json!(id),
        Space::Browser([w, h]) if valid_frame([0., 0., w, h]) => event["viewport"] = json!([w, h]),
        _ => return None,
    }
    Some(event)
}

// A transient Chrome panel may have the same PID and window level. Match
// the app window reported by the isolated page, never the first/largest one.
fn browser_event(
    pid: i32,
    viewport: [f64; 2],
    outer: [f64; 4],
    rect: [f64; 4],
    action: &str,
) -> Option<Value> {
    if !valid_frame(outer) {
        return None;
    }
    let mut event = geometry_event(pid.into(), Space::Browser(viewport), rect, action)?;
    event["browser_frame"] = json!(outer);
    Some(event)
}

impl Targets {
    fn observe(request: &Value, state: &Value) -> Option<Self> {
        let pid = state["pid"].as_i64()?;
        let window = state["window_id"].as_i64()?;
        let id = state["snapshot_id"].as_str()?;
        if pid <= 1
            || window <= 0
            || request["pid"] != pid
            || request["window_id"] != window
            || id.is_empty()
        {
            return None;
        }
        let mut frames = HashMap::new();
        for element in state["elements"].as_array()? {
            let Some(rect) = frame(&element["frame"]) else {
                continue;
            };
            let Some(i) = element["element_index"].as_u64() else {
                continue;
            };
            let token = format!("{id}:{i}");
            if element.get("element_token").is_some_and(|t| t != &token) {
                continue;
            }
            if frames.insert(token, rect).is_some() {
                return None;
            }
        }
        Some(Self {
            pid,
            window,
            frames,
        })
    }

    fn event(&self, tool: &str, args: &Value) -> Option<Value> {
        let action = match tool {
            "click" => "click",
            "type_text" => "type",
            _ => return None,
        };
        if args["pid"] != self.pid {
            return None;
        }
        let rect = self.frames.get(args["element_token"].as_str()?)?;
        geometry_event(self.pid, Space::Window(self.window), *rect, action)
    }
}

pub(super) struct Pointer {
    child: Child,
    input: ChildStdin,
    response: mpsc::Receiver<String>,
    targets: Targets,
}

impl Pointer {
    pub(super) fn start(home: &Path) -> Option<Self> {
        let helper = std::env::current_exe()
            .ok()?
            .parent()?
            .join("earendel-pointer");
        if !helper.is_file() || helper.is_symlink() {
            return None;
        }
        let mut command = earendel_child::command(&helper);
        command
            .env_clear()
            .envs(driver_env(home))
            .env("CFFIXED_USER_HOME", home)
            .current_dir(home)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        let mut child = command.spawn().ok()?;
        let input = child.stdin.take()?;
        let output = child.stdout.take()?;
        let (send, response) = mpsc::channel();
        std::thread::spawn(move || {
            for line in BufReader::new(output).lines().map_while(Result::ok) {
                if send.send(line).is_err() {
                    break;
                }
            }
        });
        Some(Self {
            child,
            input,
            response,
            targets: Targets::default(),
        })
    }

    pub(super) fn observe(&mut self, args: &Value, state: &Value) {
        let next = Targets::observe(args, state).unwrap_or_default();
        if (next.pid, next.window) != (self.targets.pid, self.targets.window) {
            // Only point to an element whose frame belongs to this snapshot.
            // Avoid covering the stronger click/type cue on subsequent reads.
            if let Some(area) = next
                .frames
                .values()
                .min_by(|a, b| a[1].total_cmp(&b[1]).then(a[0].total_cmp(&b[0])))
            {
                let _ = self.read(next.pid as i32, next.window, *area);
            }
        }
        self.targets = next;
    }

    pub(super) fn point(&mut self, tool: &str, args: &Value) -> Option<bool> {
        self.display(self.targets.event(tool, args))
    }

    pub(super) fn read(&mut self, pid: i32, window_id: i64, rect: [f64; 4]) -> Option<bool> {
        self.indicate(pid, window_id, rect, "read")
    }

    pub(super) fn indicate(
        &mut self,
        pid: i32,
        window_id: i64,
        rect: [f64; 4],
        action: &str,
    ) -> Option<bool> {
        self.display(geometry_event(
            pid.into(),
            Space::Window(window_id),
            rect,
            action,
        ))
    }

    pub(super) fn browser(
        &mut self,
        pid: i32,
        viewport: [f64; 2],
        outer: [f64; 4],
        rect: [f64; 4],
        action: &str,
    ) -> Option<bool> {
        self.display(browser_event(pid, viewport, outer, rect, action))
    }

    // Only a precise on-screen indication counts as ready. An offscreen hint
    // conveys direction and never changes the semantics of the real input.
    fn display(&mut self, event: Option<Value>) -> Option<bool> {
        let Some(event) = event else {
            return Some(false);
        };
        writeln!(self.input, "{event}").ok()?;
        let response = self
            .response
            .recv_timeout(Duration::from_millis(1400))
            .ok()?;
        Some(response == "ready")
    }
}

impl Drop for Pointer {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pointer_uses_only_current_matching_geometry_and_never_relays_input() {
        let req = json!({"pid":123,"window_id":45});
        let mut s = json!({"pid":123,"window_id":45,"snapshot_id":"s123","elements":[
            {"element_index":6,"element_token":"s123:6","label":"secret","frame":{"x":-35,"y":300,"width":84,"height":20}}]});
        let args = json!({"pid":123,"element_token":"s123:6","text":"private"});
        let targets = Targets::observe(&req, &s).unwrap();
        assert_eq!(
            targets.event("type_text", &args).unwrap(),
            json!({"pid":123,"window_id":45,"action":"type","x":-35.0,"y":300.0,"width":84.0,"height":20.0})
        );
        assert!(targets.event("click", &args).is_some());
        assert!(targets.event("get_window_state", &args).is_none());
        assert!(targets
            .event("click", &json!({"pid":124,"element_token":"s123:6"}))
            .is_none());
        assert!(targets
            .event("click", &json!({"pid":123,"element_token":"s122:6"}))
            .is_none());
        s["elements"][0]["frame"]["height"] = json!(0);
        assert!(Targets::observe(&req, &s)
            .unwrap()
            .event("click", &args)
            .is_none());
        s["window_id"] = json!(44);
        assert!(Targets::observe(&req, &s).is_none());
    }

    #[test]
    fn compact_frame_from_bundled_web_control_keeps_global_point_coordinates() {
        let args = json!({"pid":101,"window_id":202});
        let state = json!({"pid":101,"window_id":202,"snapshot_id":"s00000001","elements":[
        {"element_index":1,"element_token":"s00000001:1","role":"AXWebArea",
         "frame":{"h":773.0,"w":1020.0,"x":22.0,"y":93.0}}]});
        let t = Targets::observe(&args, &state).unwrap();
        let event = t
            .event("click", &json!({"pid":101,"element_token":"s00000001:1"}))
            .unwrap();
        assert_eq!(event["height"], 773.0);
        assert_eq!(event["width"], 1020.0);
        assert_eq!(event["y"], 93.0);
    }
    #[test]
    fn read_and_browser_geometry_use_distinct_coordinate_spaces() {
        let rect = [-16., 900., 130., 24.];
        assert_eq!(
            geometry_event(42, Space::Window(73), rect, "read"),
            Some(
                json!({"pid":42,"window_id":73,"action":"read","x":-16.0,"y":900.0,"width":130.0,"height":24.0})
            )
        );
        for action in ["click", "type", "read"] {
            let event = geometry_event(42, Space::Browser([1280., 720.]), rect, action).unwrap();
            assert!(event.get("window_id").is_none());
            assert_eq!(event["viewport"], json!([1280.0, 720.0]));
            assert_eq!(event["action"], action);
            assert_eq!(
                event["y"], 900.0,
                "do not clamp to an unrelated visible control"
            );
        }
    }

    #[test]
    fn pointer_rejects_missing_owners_unresolved_frames_and_unexpected_actions() {
        let rect = [20., 32., 80., 16.];
        for id in [-1, 0, u32::MAX as i64 + 1] {
            assert!(geometry_event(2, Space::Window(id), rect, "read").is_none());
        }
        for viewport in [[0., 10.], [1., -1.], [f64::INFINITY, 100.], [5., f64::NAN]] {
            assert!(geometry_event(2, Space::Browser(viewport), rect, "type").is_none());
        }
        assert!(geometry_event(1, Space::Window(2), rect, "click").is_none());
        assert!(geometry_event(2, Space::Window(2), rect, "scroll").is_none());
        assert!(geometry_event(2, Space::Window(2), [0., f64::NAN, 1., 1.], "read").is_none());
    }

    #[test]
    fn browser_cue_keeps_the_outer_window_separate_from_the_page_viewport() {
        let frame = [-1440., 33., 1120., 713.];
        let event = browser_event(42, [1120., 671.], frame, [1., 2., 32., 15.], "read").unwrap();
        assert_eq!(event["browser_frame"], json!(frame));
        assert_eq!(event["viewport"], json!([1120., 671.]));
        assert!(browser_event(
            42,
            [1120., 671.],
            [1., 1., 0., 713.],
            [1., 2., 32., 15.],
            "read"
        )
        .is_none());
    }
}
