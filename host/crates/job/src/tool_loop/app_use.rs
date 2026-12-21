use super::*;
use crate::app_use as au;
use std::sync::{Arc, Mutex};

impl Job {
    /// `use_app` is offered: the switch is on, the terminal is the Mac's own (the fenced levels keep the
    /// job off the person's screen) and the app carries the driver.
    pub(crate) fn offers_use_app(&self, h: &Host<'_>) -> bool {
        self.a().use_app && h.workspace.terminal() == "open" && au::driver_available()
    }

    /// What a refused `open` says: with use_app offered, also how to see the window app it built.
    pub(super) fn opens_on_screen_detail(&self, h: &Host<'_>) -> String {
        let base = crate::developer_tools::OPENS_ON_SCREEN;
        if self.offers_use_app(h) {
            format!("{base} A window app you built: start and use it with use_app (launch, read, click).")
        } else {
            base.to_string()
        }
    }

    /// One `use_app` call: the job's session (made at its first call), the action on a blocking
    /// thread, and what it clicked and read listed in the delivery.
    pub(super) async fn use_app(&self, h: &Host<'_>, arguments: &Value, turn: i64) -> JR<Value> {
        if !self.offers_use_app(h) {
            return Ok(Value::from_iter([("ok", json!(false)), ("reason", Reason::UnknownTool.value()), ("tools", self.offered_tool_names(h))]));
        }
        let shared = match self.with_state(|st| st.tl.apps.clone()) {
            Some(shared) => shared,
            None => {
                let root = h.workspace.root()?.unwrap_or_default();
                let Some(session) = au::Session::for_app(std::path::PathBuf::from(root)) else {
                    return Ok(Reason::UnknownTool.with_detail("use_app is not available in this build."));
                };
                let shared: au::Shared = Arc::new(Mutex::new(session));
                self.tl(|t| t.apps = Some(shared.clone()));
                shared
            }
        };
        let call = arguments.clone();
        let session = shared.clone();
        if h.cancel.is_set() {
            return Err(JobError::cancelled());
        }
        // A dropped tool future must stop a blocking sequence too. The current driver
        // operation may finish, but no subsequent input may be dispatched.
        let (stop, mut guard) = tokio::sync::oneshot::channel::<()>();
        let work = tokio::task::spawn_blocking(move || {
            session.lock().unwrap_or_else(|e| e.into_inner()).act_until(&call, &|| stop.is_closed())
        });
        if arguments["action"] == "sequence" {
            while !work.is_finished() {
                if h.cancel.is_set() {
                    guard.close();
                    break;
                }
                tokio::time::sleep(std::time::Duration::from_millis(40)).await;
            }
        }
        let out = work.await.map_err(|e| JobError::raise("RuntimeError", e.to_string()))?;
        let facts = shared.lock().unwrap_or_else(|e| e.into_inner()).facts.clone();
        for fact in facts {
            self.delivery_note(fact);
        }
        self.history_push(Value::from_iter([
            ("step", json!(turn)),
            ("phase", s("use_app")),
            ("action", arguments["action"].clone()),
            ("ok", out["ok"].clone()),
            ("screenshot", out["screenshot"].clone()),
        ]));
        Ok(out)
    }

    /// Ends the apps the job launched (finish, the job's end): nothing it started outlives it.
    pub(crate) fn close_apps(&self) {
        if let Some(shared) = self.with_state(|st| st.tl.apps.clone()) {
            shared.lock().unwrap_or_else(|e| e.into_inner()).close();
        }
    }

    /// The picture of the page the last check_web opened, for the card.
    pub(crate) fn web_screenshot(&self) -> Option<String> {
        self.with_state(|st| st.tl.web_shot.clone())
    }

    /// The last screenshots of the job's apps, project-relative, for the card.
    pub(crate) fn app_screenshots(&self) -> Vec<String> {
        let Some(shared) = self.with_state(|st| st.tl.apps.clone()) else { return Vec::new() };
        let shots = shared.lock().unwrap_or_else(|e| e.into_inner()).screenshots.clone();
        shots[shots.len().saturating_sub(au::SHOTS_ON_CARD)..].to_vec()
    }
}
