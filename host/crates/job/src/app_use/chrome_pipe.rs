//! One visible, isolated Chrome app window. The host chooses CDP methods and validates
//! URLs. No debugger port, connection to an existing browser or shell command.
use serde_json::Value;
use std::path::Path;

#[cfg(not(target_os = "macos"))]
pub(super) struct Chrome;

#[cfg(not(target_os = "macos"))]
impl Chrome {
    pub(super) fn open(_: &str, _: &Path, _: Option<&dyn Fn() -> bool>) -> Result<Self, String> {
        Err("The Chrome window needs macOS.".into())
    }
    pub(super) fn pid(&self) -> i32 {
        -1
    }
    pub(super) fn call(&mut self, _: &str, _: Value) -> Result<Value, String> {
        Err("The Chrome window needs macOS.".into())
    }
}

#[cfg(target_os = "macos")]
pub(super) struct Chrome {
    pid: i32,
    calls: Option<std::sync::mpsc::Sender<mac::Call>>,
    worker: Option<std::thread::JoinHandle<Result<(), String>>>,
}

#[cfg(target_os = "macos")]
impl Chrome {
    /// The caller owns a fresh private home and removes it after dropping Chrome.
    pub(super) fn open(
        url: &str,
        home: &Path,
        handoff: Option<&dyn Fn() -> bool>,
    ) -> Result<Self, String> {
        let mut process = mac::Process::start(home, handoff.is_some())
            .map_err(|e| format!("Could not launch an isolated Google Chrome window ({e})."))?;
        let session = process.attach(url, handoff)?;
        let pid = process.pid();
        let (calls, commands) = std::sync::mpsc::channel();
        // One owner of both descriptors, even while the model is thinking.
        let worker = std::thread::Builder::new()
            .name("chrome-pipe".into())
            .spawn(move || process.serve(session, commands))
            .map_err(|_| "Could not start the browser reader.")?;
        Ok(Self {
            pid,
            calls: Some(calls),
            worker: Some(worker),
        })
    }

    pub(super) fn pid(&self) -> i32 {
        if self.worker.as_ref().is_some_and(|w| !w.is_finished()) {
            self.pid
        } else {
            -1
        }
    }

    pub(super) fn call(&mut self, method: &str, params: Value) -> Result<Value, String> {
        let (reply, result) = std::sync::mpsc::channel();
        if let Some(calls) = &self.calls {
            if calls.send((method.to_owned(), params, reply)).is_ok() {
                if let Ok(value) = result.recv() {
                    return value;
                }
            }
        }
        self.finish()?;
        Err("Chrome stopped.".into())
    }

    fn finish(&mut self) -> Result<(), String> {
        self.calls.take();
        if let Some(worker) = self.worker.take() {
            return worker.join().map_err(|_| "Chrome reader stopped.")?;
        }
        Ok(())
    }
}

#[cfg(target_os = "macos")]
impl Drop for Chrome {
    fn drop(&mut self) {
        let _ = self.finish();
    }
}

#[cfg(target_os = "macos")]
mod mac {
    use super::{Path, Value};
    use earendel_sandbox::ffi;
    use rustix::event::{poll, PollFd, PollFlags, Timespec};
    use rustix::fs::{fcntl_setfl, OFlags};
    use rustix::io::{fcntl_setfd, Errno, FdFlags};
    use rustix::process::{
        kill_process_group, waitid, waitpid, Pid, Signal, WaitId, WaitIdOptions, WaitOptions,
    };
    use serde_json::json;
    use std::collections::BTreeMap;
    use std::ffi::CString;
    use std::fs::{DirBuilder, File};
    use std::io::{self, BufRead, BufReader};
    use std::os::fd::{AsFd, AsRawFd, OwnedFd};
    use std::os::unix::fs::DirBuilderExt;
    use std::sync::mpsc::{self, RecvTimeoutError};
    use std::time::{Duration, Instant};
    use url::Url;

    const BINARY: &str = "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome";
    // Chrome may replace --app=about:blank with its new tab page. A fixed
    // inert data document opens an app window without contacting a server.
    const START: &str = "data:text/html,%3Ctitle%3EEarendel%3C/title%3E";
    const TIMEOUT: &str = "Chrome did not reply in time.";
    const CLOSED: &str = "Chrome closed its debugging pipe.";
    const LIMIT: usize = 16 * 1024 * 1024;

    pub(super) type Call = (String, Value, mpsc::Sender<Result<Value, String>>);

    pub(super) struct Process {
        child: Option<Pid>,
        pipe: Pipe,
    }

    fn cloexec_pipe() -> io::Result<(OwnedFd, OwnedFd)> {
        let (r, w) = rustix::pipe::pipe()?;
        fcntl_setfd(&r, FdFlags::CLOEXEC)?;
        fcntl_setfd(&w, FdFlags::CLOEXEC)?;
        Ok((r, w))
    }

    impl Process {
        pub(super) fn start(home: &Path, location_bar: bool) -> io::Result<Self> {
            if !home.is_absolute()
                || !home.symlink_metadata()?.is_dir()
                || home.read_dir()?.next().is_some()
            {
                return Err(io::Error::other("expected an empty private browser folder"));
            }
            let home = home
                .to_str()
                .ok_or_else(|| io::Error::other("invalid browser folder"))?;
            let cwd = CString::new(home)?;
            // The person must see and be able to check the address when signing in.
            let mut argv = vec![
                CString::new(BINARY)?,
                CString::new(if location_bar {
                    "--new-window".into()
                } else {
                    format!("--app={START}")
                })?,
                CString::new(format!("--user-data-dir={home}/profile"))?,
                CString::new("--remote-debugging-pipe")?,
                CString::new("--force-renderer-accessibility")?,
                CString::new("--no-first-run")?,
                CString::new("--no-default-browser-check")?,
                CString::new("--deny-permission-prompts")?,
                CString::new("--disable-notifications")?,
                CString::new("--disable-default-apps")?,
                CString::new("--disable-extensions")?,
                CString::new("--disable-sync")?,
                CString::new("--disable-background-networking")?,
                CString::new("--disable-component-update")?,
                CString::new("--use-mock-keychain")?,
                CString::new("--password-store=basic")?,
            ];
            if location_bar {
                argv.push(CString::new("about:blank")?);
            }
            let envp = [
                CString::new(format!("HOME={home}"))?,
                CString::new(format!("CFFIXED_USER_HOME={home}"))?,
                CString::new(format!("TMPDIR={home}/tmp/"))?,
            ];
            for name in ["profile", "tmp"] {
                DirBuilder::new()
                    .mode(0o700)
                    .create(Path::new(home).join(name))?;
            }
            let null = File::options().write(true).open("/dev/null")?;
            let (pipe, child_read, child_write) = Pipe::pair()?;
            // The sandbox spawn path closes all unrelated descriptors by default and
            // safely remaps even overlapping, low-numbered pipes to Chrome's 3 and 4.
            let pid = ffi::spawn(&ffi::Spawn {
                path: &argv[0],
                argv: &argv,
                envp: &envp,
                cwd: Some(&cwd),
                stdin: ffi::Stdin::DevNull,
                stdout: null.as_fd(),
                stderr: null.as_fd(),
                inherit: &[child_read.as_raw_fd(), child_write.as_raw_fd()],
                new_session: true,
                limits: None,
            })?;
            let pid = Pid::from_raw(pid)
                .filter(|p| *p != Pid::INIT)
                .ok_or_else(|| io::Error::other("invalid Chrome process"))?;
            Ok(Self {
                child: Some(pid),
                pipe,
            })
        }

        pub(super) fn pid(&self) -> i32 {
            self.child.map_or(-1, |p| p.as_raw_nonzero().get())
        }

        pub(super) fn attach(
            &mut self,
            url: &str,
            handoff: Option<&dyn Fn() -> bool>,
        ) -> Result<String, String> {
            let until = Instant::now() + super::super::LAUNCH_WAIT;
            if let Some(ready) = handoff {
                let (id, session) = self.pipe.initial(self.pid(), until, true)?;
                self.pipe.navigate(&session, url, until)?;
                // No page subscription, paused requests, input, or page reader
                // during sign-in. Only the person operates the temporary profile.
                self.pipe.request(
                    None,
                    "Target.detachFromTarget",
                    json!({"sessionId":session}),
                    until,
                )?;
                if !ready() {
                    return Err("Sign-in cancelled or timed out.".into());
                }
                let until = Instant::now() + super::super::LAUNCH_WAIT;
                let pages = self
                    .pipe
                    .request(None, "Target.getTargets", json!({}), until)?;
                if !Pipe::returned(&pages, &id, url) {
                    return Err("Return to the requested site in the original window and close any other tabs before resuming.".into());
                }
                let session = self.pipe.bind(&id, until)?;
                self.pipe.protect(&id, &session, url, until)?;
                return Ok(session);
            }
            self.pipe.attach(self.pid(), url, until)
        }

        pub(super) fn serve(
            mut self,
            session: String,
            commands: mpsc::Receiver<Call>,
        ) -> Result<(), String> {
            loop {
                // A navigation may start after a mouse or JS command has returned.
                // Keep processing paused documents between calls and before new input.
                let next = match commands.recv_timeout(Duration::from_millis(25)) {
                    Ok(call) => Some(call),
                    Err(RecvTimeoutError::Disconnected) => return Ok(()),
                    Err(RecvTimeoutError::Timeout) => None,
                };
                self.pipe.pump()?;
                if let Some((method, params, reply)) = next {
                    let result = self.call(&session, &method, params);
                    if reply.send(result).is_err() || self.child.is_none() {
                        return Ok(());
                    }
                }
            }
        }

        fn call(&mut self, session: &str, method: &str, params: Value) -> Result<Value, String> {
            if self.child.is_none() {
                return Err(CLOSED.into());
            }
            let reply = self.pipe.exchange(
                Some(session),
                method,
                params,
                Instant::now() + super::super::CALL_TIMEOUT,
            );
            if reply.is_err() {
                self.stop();
            }
            // A well-framed rejection (for example a stale execution context)
            // leaves the pipe usable. Never replay a command automatically.
            Pipe::result(method, reply?)
        }

        fn stop(&mut self) {
            let Some(pid) = self.child.take() else { return };
            // Only signal our own session. Keep its leader unreaped until after the
            // last group signal, so the PID cannot be reused by an unrelated app.
            let until = Instant::now() + Duration::from_millis(350);
            let mut sent = false;
            loop {
                match waitid(
                    WaitId::Pid(pid),
                    WaitIdOptions::EXITED | WaitIdOptions::NOWAIT | WaitIdOptions::NOHANG,
                ) {
                    Err(Errno::INTR) => continue,
                    Err(_) => return,
                    Ok(Some(_)) => break,
                    Ok(None) if Instant::now() >= until => break,
                    Ok(None) => {
                        if !sent {
                            let _ = kill_process_group(pid, Signal::TERM);
                            sent = true;
                        }
                        std::thread::sleep(Duration::from_millis(15));
                    }
                }
            }
            let _ = kill_process_group(pid, Signal::KILL);
            while let Err(Errno::INTR) = waitpid(Some(pid), WaitOptions::empty()) {}
        }
    }

    impl Drop for Process {
        fn drop(&mut self) {
            self.stop()
        }
    }

    fn wait(fd: &impl AsFd, flag: PollFlags, until: Instant) -> Result<(), String> {
        let mut fds = [PollFd::new(fd, flag)];
        loop {
            let left = until
                .checked_duration_since(Instant::now())
                .ok_or(TIMEOUT)?;
            let timeout = Timespec::try_from(left).map_err(|_| TIMEOUT)?;
            match poll(&mut fds, Some(&timeout)) {
                Err(Errno::INTR) => continue,
                Ok(0) => return Err(TIMEOUT.into()),
                Ok(_) => return Ok(()),
                Err(_) => return Err(CLOSED.into()),
            }
        }
    }

    struct Navigation {
        origin: url::Origin,
        target: String,
        session: String,
    }

    impl Navigation {
        fn origin(address: &str) -> Option<url::Origin> {
            let url = Url::parse(address).ok()?;
            (matches!(url.scheme(), "http" | "https")
                && url.username().is_empty()
                && url.password().is_none())
            .then(|| url.origin())
        }

        fn event(&self, msg: &Value) -> Result<Option<(&'static str, Value)>, String> {
            let params = &msg["params"];
            let ours = msg["sessionId"].as_str() == Some(self.session.as_str());
            match msg["method"].as_str() {
                Some(
                    "Target.targetCreated" | "Target.targetInfoChanged" | "Target.attachedToTarget",
                ) => {
                    let t = &params["targetInfo"];
                    if t["type"] == "page" && t["targetId"] != self.target {
                        return Err("Stopped because Chrome opened another page.".into());
                    }
                }
                Some("Page.javascriptDialogOpening") if ours => {
                    return Err("Stopped because Chrome requires a dialog decision.".into())
                }
                Some("Page.windowOpen") if ours => {
                    return Err("Stopped because the page requested another window.".into())
                }
                Some("Target.targetDestroyed" | "Target.targetCrashed")
                    if params["targetId"] == self.target =>
                {
                    return Err(CLOSED.into())
                }
                Some("Target.detachedFromTarget") if params["sessionId"] == self.session => {
                    return Err(CLOSED.into())
                }
                Some("Fetch.requestPaused") => {
                    if !ours || params["resourceType"] != "Document" {
                        return Err("Unexpected Chrome interception.".into());
                    }
                    let id = params["requestId"]
                        .as_str()
                        .filter(|v| !v.is_empty())
                        .ok_or("Missing document request ID.")?;
                    // Redirects have a fresh paused request. Check each hop independently.
                    let allowed = params["request"]["url"]
                        .as_str()
                        .and_then(Self::origin)
                        .is_some_and(|o| o == self.origin);
                    return if allowed {
                        Ok(Some(("Fetch.continueRequest", json!({"requestId":id}))))
                    } else {
                        Ok(Some((
                            "Fetch.failRequest",
                            json!({"requestId":id,"errorReason":"BlockedByClient"}),
                        )))
                    };
                }
                _ => {}
            }
            Ok(None)
        }
    }

    struct Pipe {
        guard: Option<Navigation>,
        pending: BTreeMap<u64, Instant>,
        reader: BufReader<File>,
        writer: OwnedFd,
        id: u64,
    }

    impl Pipe {
        fn pair() -> io::Result<(Self, OwnedFd, OwnedFd)> {
            let (child_read, writer) = cloexec_pipe()?;
            let (reader, child_write) = cloexec_pipe()?;
            fcntl_setfl(&reader, OFlags::NONBLOCK)?;
            fcntl_setfl(&writer, OFlags::NONBLOCK)?;
            ffi::no_sigpipe(writer.as_fd())?;
            Ok((
                Self {
                    guard: None,
                    pending: BTreeMap::new(),
                    reader: BufReader::new(File::from(reader)),
                    writer,
                    id: 0,
                },
                child_read,
                child_write,
            ))
        }

        fn attach(&mut self, pid: i32, url: &str, until: Instant) -> Result<String, String> {
            let (id, session) = self.initial(pid, until, false)?;
            self.protect(&id, &session, url, until)?;
            self.navigate(&session, url, until)?;
            Ok(session)
        }

        fn returned(targets: &Value, id: &str, origin: &str) -> bool {
            let mut pages = targets["targetInfos"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|v| v["type"] == "page");
            let Some(page) = pages.next() else {
                return false;
            };
            if pages.next().is_some()
                || page["targetId"] != id
                || !page["openerId"].is_null()
                || !page["subtype"].is_null()
            {
                return false;
            }
            let Some(raw) = page["url"].as_str() else {
                return false;
            };
            let Ok(url) = Url::parse(raw) else {
                return false;
            };
            url.scheme() == "https"
                && url.username().is_empty()
                && url.password().is_none()
                && url.query().is_none()
                && url.fragment().is_none()
                && Some(url.origin()) == Navigation::origin(origin)
        }

        fn initial(
            &mut self,
            pid: i32,
            until: Instant,
            private: bool,
        ) -> Result<(String, String), String> {
            self.request(
                None,
                "Browser.setDownloadBehavior",
                json!({"behavior":"deny"}),
                until,
            )?;
            let processes = self.request(None, "SystemInfo.getProcessInfo", json!({}), until)?;
            if !processes["processInfo"].as_array().is_some_and(|list| {
                list.iter()
                    .any(|p| p["type"] == "browser" && p["id"] == pid)
            }) {
                return Err("The Chrome browser process does not match the launched app.".into());
            }
            loop {
                let targets = self.request(None, "Target.getTargets", json!({}), until)?;
                let mut pages = targets["targetInfos"]
                    .as_array()
                    .ok_or("Missing Chrome targets.")?
                    .iter()
                    .filter(|t| t["type"] == "page");
                let Some(page) = pages.next() else {
                    std::thread::sleep(Duration::from_millis(50));
                    continue;
                };
                if pages.next().is_some()
                    || !page["openerId"].is_null()
                    || !page["subtype"].is_null()
                {
                    return Err("Chrome did not present a single app page.".into());
                }
                match page["url"].as_str() {
                    Some(START | "about:blank") => {}
                    Some("") => {
                        std::thread::sleep(Duration::from_millis(50));
                        continue;
                    }
                    _ => return Err("Unexpected Chrome startup page.".into()),
                }
                let id = page["targetId"]
                    .as_str()
                    .filter(|s| !s.is_empty())
                    .ok_or("Missing Chrome page ID.")?;
                if private {
                    // Create a private context owned by this connection. The
                    // download policy is scoped separately from the blank tab.
                    let context = self.request(
                        None,
                        "Target.createBrowserContext",
                        json!({"disposeOnDetach":true}),
                        until,
                    )?;
                    let key = context["browserContextId"]
                        .as_str()
                        .filter(|v| !v.is_empty())
                        .ok_or("Missing private browser context.")?;
                    self.request(
                        None,
                        "Browser.setDownloadBehavior",
                        json!({"behavior":"deny","browserContextId":key}),
                        until,
                    )?;
                    let created = self.request(
                        None,
                        "Target.createTarget",
                        json!({"url":"about:blank","browserContextId":key,"newWindow":true}),
                        until,
                    )?;
                    let target = created["targetId"]
                        .as_str()
                        .filter(|t| !t.is_empty() && *t != id)
                        .ok_or("Missing private page.")?;
                    self.request(None, "Target.closeTarget", json!({"targetId":id}), until)?;
                    return Ok((target.to_owned(), self.bind(target, until)?));
                }
                return Ok((id.to_string(), self.bind(id, until)?));
            }
        }

        fn bind(&mut self, id: &str, until: Instant) -> Result<String, String> {
            let attached = self.request(
                None,
                "Target.attachToTarget",
                json!({"targetId":id, "flatten":true}),
                until,
            )?;
            let session = attached["sessionId"]
                .as_str()
                .filter(|s| !s.is_empty())
                .ok_or("Chrome did not attach the page.")?;
            Ok(session.to_owned())
        }

        fn protect(
            &mut self,
            id: &str,
            session: &str,
            url: &str,
            until: Instant,
        ) -> Result<(), String> {
            self.guard = Some(Navigation {
                origin: Navigation::origin(url).ok_or("Invalid browser origin.")?,
                target: id.to_owned(),
                session: session.to_owned(),
            });
            self.request(
                None,
                "Target.setDiscoverTargets",
                json!({"discover":true,"filter":[{"type":"page"}]}),
                until,
            )?;
            self.request(Some(session), "Page.enable", json!({}), until)?;
            // Never pause ordinary stylesheet, image, script or data requests.
            self.request(Some(session),"Fetch.enable",json!({"patterns":[{"urlPattern":"*","resourceType":"Document","requestStage":"Request"}]}),until)?;
            Ok(())
        }

        fn navigate(&mut self, session: &str, url: &str, until: Instant) -> Result<(), String> {
            let nav = self.request(Some(session), "Page.navigate", json!({"url":url}), until)?;
            if nav["isDownload"] == true
                || !nav["errorText"].is_null()
                || nav["frameId"].as_str().is_none_or(str::is_empty)
            {
                return Err("Chrome could not load the requested page.".into());
            }
            Ok(())
        }

        fn request(
            &mut self,
            session: Option<&str>,
            method: &str,
            params: Value,
            until: Instant,
        ) -> Result<Value, String> {
            Self::result(method, self.exchange(session, method, params, until)?)
        }

        fn result(method: &str, mut reply: Value) -> Result<Value, String> {
            if let Some(code) = reply["error"]["code"].as_i64() {
                return Err(format!("Chrome rejected {method} (code {code})."));
            }
            Ok(reply["result"].take())
        }

        // Never nest blocking exchanges. A navigation reply and the replies to
        // Fetch commands can arrive in either order, interleaved with more events.
        fn event(&mut self, msg: &Value, until: Instant) -> Result<(), String> {
            let Some(guard) = self.guard.as_ref() else {
                return Ok(());
            };
            if let Some(id) = msg["id"].as_u64() {
                if self.pending.remove(&id).is_some()
                    && (msg["sessionId"] != guard.session || !msg["result"].is_object())
                {
                    return Err("Chrome could not apply the document policy.".into());
                }
            } else if let Some((method, params)) = guard.event(msg)? {
                if self.pending.len() >= 128 {
                    return Err("Too many pending browser documents.".into());
                }
                let session = guard.session.clone();
                let id = self.send(Some(&session), method, params, until)?;
                self.pending
                    .insert(id, Instant::now() + Duration::from_secs(5));
            }
            Ok(())
        }

        fn deadline(&self, until: Instant) -> Instant {
            self.pending
                .first_key_value()
                .map_or(until, |(_, d)| until.min(*d))
        }

        // The reader is nonblocking. Only wait for a frame after seeing its
        // first byte. Bound event floods even when no host request is pending.
        fn pump(&mut self) -> Result<(), String> {
            let until = Instant::now() + Duration::from_secs(2);
            let mut budget = LIMIT;
            loop {
                let deadline = self.deadline(until);
                if Instant::now() >= deadline {
                    return Err(TIMEOUT.into());
                }
                match self.reader.fill_buf() {
                    Err(e) if e.kind() == io::ErrorKind::WouldBlock => return Ok(()),
                    Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                    Err(_) | Ok([]) => return Err(CLOSED.into()),
                    Ok(_) => {}
                }
                let msg = self.frame(&mut budget, deadline)?;
                self.event(&msg, deadline)?;
            }
        }

        fn send(
            &mut self,
            session: Option<&str>,
            method: &str,
            params: Value,
            until: Instant,
        ) -> Result<u64, String> {
            self.id += 1;
            let mut msg = json!({"id":self.id, "method":method, "params":params});
            if let Some(s) = session {
                msg["sessionId"] = json!(s);
            }
            let mut data = serde_json::to_vec(&msg).map_err(|_| "Invalid Chrome request.")?;
            data.push(0);
            if data.len() > LIMIT {
                return Err("Chrome request is too large.".into());
            }
            let mut bytes = &data[..];
            while !bytes.is_empty() {
                wait(&self.writer, PollFlags::OUT, until)?;
                match rustix::io::write(&self.writer, bytes) {
                    Err(Errno::INTR | Errno::AGAIN) => continue,
                    Err(_) | Ok(0) => return Err(CLOSED.into()),
                    Ok(n) => bytes = &bytes[n..],
                }
            }
            Ok(self.id)
        }

        fn exchange(
            &mut self,
            session: Option<&str>,
            method: &str,
            params: Value,
            until: Instant,
        ) -> Result<Value, String> {
            let id = self.send(session, method, params, until)?;
            let mut budget = LIMIT;
            loop {
                let deadline = self.deadline(until);
                if Instant::now() >= deadline {
                    return Err(TIMEOUT.into());
                }
                let reply = self.frame(&mut budget, deadline)?;
                if reply["id"] != id || reply["sessionId"].as_str() != session {
                    self.event(&reply, deadline)?;
                    continue;
                }
                if !reply["result"].is_object() && !reply["error"]["code"].is_i64() {
                    return Err("Chrome returned no result.".into());
                }
                return Ok(reply);
            }
        }

        fn frame(&mut self, budget: &mut usize, until: Instant) -> Result<Value, String> {
            let mut frame = Vec::new();
            loop {
                if self.reader.buffer().is_empty() {
                    wait(self.reader.get_ref(), PollFlags::IN, until)?;
                }
                let buf = match self.reader.fill_buf() {
                    Err(e)
                        if matches!(
                            e.kind(),
                            io::ErrorKind::Interrupted | io::ErrorKind::WouldBlock
                        ) =>
                    {
                        continue
                    }
                    Err(_) | Ok([]) => return Err(CLOSED.into()),
                    Ok(buf) => buf,
                };
                let end = buf.iter().position(|&b| b == 0);
                let n = end.unwrap_or(buf.len());
                let used = n + usize::from(end.is_some());
                *budget = budget
                    .checked_sub(used)
                    .ok_or("Chrome reply is too large.")?;
                frame.extend_from_slice(&buf[..n]);
                self.reader.consume(used);
                if end.is_some() {
                    return serde_json::from_slice(&frame)
                        .map_err(|_| "Invalid Chrome reply.".into());
                }
            }
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use std::io::Write;

        #[test]
        fn private_login_returns_to_the_same_single_tab_and_origin_only() {
            let origin = "https://reports.example";
            let page = |id: &str, url: &str| json!({"type":"page","targetId":id,"url":url});
            let ok = page("p", "https://reports.example/summary");
            assert!(Pipe::returned(&json!({"targetInfos":[ok]}), "p", origin));
            for bad in [
                json!([ok, ok]),
                json!([page("other", origin)]),
                json!([page("p", "https://accounts.example/")]),
                json!([page("p", "https://reports.example:8443")]),
                json!([page("p", "https://reports.example/?code=one")]),
                json!([page("p", "https://reports.example/#access_token=x")]),
                json!([page("p", "https://user@reports.example")]),
                json!([page("p", "http://reports.example/")]),
                json!([]),
            ] {
                assert!(!Pipe::returned(&json!({"targetInfos":bad}), "p", origin));
            }
        }

        #[test]
        fn follows_only_its_flat_session_through_events_and_split_replies() {
            exercise_startup("about:blank");
        }

        #[test]
        fn accepts_the_exact_inert_app_document() {
            exercise_startup("data:text/html,%3Ctitle%3EEarendel%3C/title%3E");
        }

        fn exercise_startup(start_url: &'static str) {
            let (mut pipe, reader, writer) = Pipe::pair().unwrap();
            let peer = std::thread::spawn(move || {
                let mut from_host = BufReader::new(File::from(reader));
                let mut to_host = File::from(writer);
                for (id, method, result) in [
                    (1, "Browser.setDownloadBehavior", json!({})),
                    (
                        2,
                        "SystemInfo.getProcessInfo",
                        json!({"processInfo":[{"type":"browser","id":9}]}),
                    ),
                    (
                        3,
                        "Target.getTargets",
                        json!({"targetInfos":[{"type":"worker"},{"type":"page","targetId":"p","url":start_url}]}),
                    ),
                    (4, "Target.attachToTarget", json!({"sessionId":"s"})),
                    (5, "Target.setDiscoverTargets", json!({})),
                    (6, "Page.enable", json!({})),
                    (7, "Fetch.enable", json!({})),
                    (8, "Page.navigate", json!({"frameId":"main"})),
                    (
                        9,
                        "Runtime.evaluate",
                        json!({"result":{"value":"x".repeat(24000)}}),
                    ),
                ] {
                    let mut line = Vec::new();
                    from_host.read_until(0, &mut line).unwrap();
                    assert_eq!(line.pop(), Some(0));
                    let req: Value = serde_json::from_slice(&line).unwrap();
                    assert_eq!(req["id"], id);
                    assert_eq!(req["method"], method);
                    let mut reply = json!({"id":id,"result":result});
                    if id == 1 {
                        assert_eq!(req["params"]["behavior"], "deny");
                    }
                    if id == 4 {
                        assert_eq!(req["params"], json!({"targetId":"p","flatten":true}));
                    }
                    if id == 7 {
                        assert_eq!(
                            req["params"]["patterns"],
                            json!([{"urlPattern":"*","resourceType":"Document","requestStage":"Request"}])
                        );
                    }
                    if id == 8 {
                        assert_eq!(req["params"]["url"], "https://example.invalid/");
                    }
                    if id >= 6 {
                        assert_eq!(req["sessionId"], "s");
                        to_host.write_all(b"{\"method\":\"event\"}\0{\"id\":5,\"sessionId\":\"elsewhere\",\"result\":{}}\0").unwrap();
                        reply["sessionId"] = json!("s");
                    } else {
                        assert!(req.get("sessionId").is_none());
                    }
                    write!(to_host, "{reply}\0").unwrap();
                }
            });
            let until = Instant::now() + Duration::from_secs(3);
            let session = pipe.attach(9, "https://example.invalid/", until).unwrap();
            let result = pipe
                .request(Some(&session), "Runtime.evaluate", json!({}), until)
                .unwrap();
            assert_eq!(result["result"]["value"], "x".repeat(24000));
            peer.join().unwrap();
        }

        #[test]
        fn navigation_does_not_wait_for_itself_or_lose_the_reply_to_a_paused_document() {
            for ack_first in [true, false] {
                let (mut pipe, _reader, writer) = Pipe::pair().unwrap();
                pipe.guard = Some(Navigation {
                    origin: Navigation::origin("https://example.invalid").unwrap(),
                    target: "main".into(),
                    session: "s".into(),
                });
                let mut peer = File::from(writer);
                let paused = json!({"method":"Fetch.requestPaused","sessionId":"s","params":{"resourceType":"Document","requestId":"r","request":{"url":"https://example.invalid/"}}});
                let nav = json!({"id":1,"sessionId":"s","result":{"frameId":"main"}});
                let ack = json!({"id":2,"sessionId":"s","result":{}});
                let (first, last) = if ack_first { (ack, nav) } else { (nav, ack) };
                write!(peer, "{paused}\0{first}\0{last}\0").unwrap();
                let result = pipe
                    .request(
                        Some("s"),
                        "Page.navigate",
                        json!({"url":"https://example.invalid/"}),
                        Instant::now() + Duration::from_secs(2),
                    )
                    .unwrap();
                assert_eq!(result["frameId"], "main");
                assert_eq!(pipe.id, 2);
                pipe.pump().unwrap();
                assert!(pipe.pending.is_empty());
            }
        }

        #[test]
        fn paused_documents_are_checked_on_every_redirect_even_between_commands() {
            let (mut pipe, reader, writer) = Pipe::pair().unwrap();
            pipe.guard = Some(Navigation {
                origin: Navigation::origin("https://example.invalid/path").unwrap(),
                target: "main".into(),
                session: "s".into(),
            });
            let mut from_host = BufReader::new(File::from(reader));
            let mut to_host = File::from(writer);
            for (url, method) in [
                ("https://EXAMPLE.invalid:443/other", "Fetch.continueRequest"),
                (
                    "https://example.invalid.other.invalid/",
                    "Fetch.failRequest",
                ),
                ("http://example.invalid/", "Fetch.failRequest"),
                ("https://example.invalid:8443/", "Fetch.failRequest"),
                ("https://user@example.invalid/", "Fetch.failRequest"),
                ("data:text/plain,x", "Fetch.failRequest"),
            ] {
                let paused = json!({"method":"Fetch.requestPaused","sessionId":"s","params":{"resourceType":"Document","requestId":"r","request":{"url":url}}});
                write!(to_host, "{paused}\0").unwrap();
                pipe.pump().unwrap();
                assert!(!pipe.pending.is_empty());
                let mut packet = Vec::new();
                from_host.read_until(0, &mut packet).unwrap();
                packet.pop();
                let sent: Value = serde_json::from_slice(&packet).unwrap();
                assert_eq!(sent["method"], method);
                assert_eq!(sent["params"]["requestId"], "r");
                let ack = json!({"sessionId":"s","id":sent["id"],"result":{}});
                write!(to_host, "{ack}\0").unwrap();
                pipe.pump().unwrap();
                assert!(pipe.pending.is_empty());
            }
            let popup = json!({"method":"Target.targetCreated","params":{"targetInfo":{"type":"page","targetId":"other"}}});
            write!(to_host, "{popup}\0").unwrap();
            assert!(pipe.pump().unwrap_err().contains("another page"));
        }

        #[test]
        fn refuses_ambiguous_pages_without_attaching() {
            let (mut pipe, _reader, writer) = Pipe::pair().unwrap();
            let mut to_host = File::from(writer);
            for (id, result) in [
                (1, json!({})),
                (2, json!({"processInfo":[{"type":"browser","id":9}]})),
                (
                    3,
                    json!({"targetInfos":[{"type":"page","targetId":"a"},{"type":"page","targetId":"b"}]}),
                ),
            ] {
                write!(to_host, "{}\0", json!({"id":id,"result":result})).unwrap();
            }
            assert!(pipe
                .attach(
                    9,
                    "https://example.invalid/",
                    Instant::now() + Duration::from_secs(1)
                )
                .unwrap_err()
                .contains("single app page"));
            assert_eq!(pipe.id, 3);
        }

        #[test]
        fn rejects_partial_frames_over_budget_on_eof_or_after_deadline() {
            let (mut pipe, _reader, writer) = Pipe::pair().unwrap();
            let mut to_host = File::from(writer);
            to_host.write_all(b"12345").unwrap();
            let until = Instant::now() + Duration::from_secs(1);
            assert!(pipe.frame(&mut 4, until).unwrap_err().contains("too large"));
            assert_eq!(
                pipe.frame(&mut 64, Instant::now() + Duration::from_millis(30))
                    .unwrap_err(),
                TIMEOUT
            );
            drop(to_host);
            assert_eq!(pipe.frame(&mut 64, until).unwrap_err(), CLOSED);
        }
    }
}
