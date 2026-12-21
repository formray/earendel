use super::*;
use std::fs;
use std::path::Path;

use std::io::{self, Write};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::sync::Mutex;

// Operational memory is private to one project directory, never a global Markdown
// skill. A review names a saved observation, never client-supplied tool arguments.
static LOCK: Mutex<()> = Mutex::new(());

fn key(dir: &Path) -> String {
    pycompat::text::sha256_hex(dir.to_string_lossy().as_bytes())
}

fn identity(dir: &Path) -> Option<String> {
    let m = dir.symlink_metadata().ok()?;
    m.is_dir().then(|| format!("{}:{}", m.dev(), m.ino()))
}

fn file(ctx: &Ctx, id: &str) -> Option<std::path::PathBuf> {
    if id.len() != 64 || !id.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    Some(
        dsl::base(ctx)
            .ok()?
            .join("checks")
            .join(format!("{id}.json")),
    )
}

fn load(path: &Path) -> Option<Value> {
    let bytes = fs::read(path).ok()?;
    let state: Value = serde_json::from_slice(&bytes).ok()?;
    state["history"].as_array()?;
    Some(state)
}

fn save(path: &Path, state: &mut Value) -> io::Result<()> {
    state["token"] = json!(earendel_chat::store::new_id());
    fs::create_dir_all(path.parent().unwrap())?;
    let tmp = path.with_extension(earendel_chat::store::new_id());
    let mut f = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&tmp)?;
    f.write_all(state.to_string().as_bytes())
        .and_then(|_| fs::rename(&tmp, path))
        .inspect_err(|_| {
            let _ = fs::remove_file(tmp);
        })
}

// Only built-in project test profiles and conventional suite directories.
// No source text, console output, shell commands, requests or arbitrary filenames.
fn suite(row: &Value) -> Option<(&str, &str)> {
    let profile = row["profile"].as_str()?;
    let path = if row["path"].is_null() {
        ""
    } else {
        row["path"].as_str()?
    };
    match (profile, path) {
        ("python_test" | "node_test", "" | "tests" | "test" | "spec" | "__tests__")
        | ("cargo_test", "" | "Cargo.toml") => Some((profile, path)),
        _ => None,
    }
}

fn active(state: &Value) -> &Value {
    state["history"]
        .as_array()
        .and_then(|h| h.last())
        .unwrap_or(&Value::Null)
}

/// Consume the host's run_one_check records after the job ends, not a mutable
/// journal in the project or the model's description. Last attempt wins.
pub(crate) fn observe(ctx: &Ctx, dir: &Path, job: &str, result: &Value, delivered: bool) {
    if !dsl::enabled(ctx).unwrap_or(false) || result["reason"] == "needs_clarification" {
        return;
    }
    let Some(rows) = result["history"].as_array() else {
        return;
    };
    if let Some(root) = identity(dir) {
        // A learning failure must never change the job outcome.
        let _ = dsl::experience::observe(ctx, &root, job, rows, delivered && result["ok"] == true);
    }
    let mut seen = std::collections::BTreeSet::new();
    let mut checks = vec![];
    for row in rows.iter().rev() {
        if row["phase"] != "check"
            || !matches!(
                row["origin"].as_str(),
                Some("actor" | "finish" | "combined")
            )
        {
            continue;
        }
        let Some(args) = suite(row) else { continue };
        if !seen.insert(args) {
            continue;
        }
        let passed = row["ok"] == true
            && row["exit_code"] == 0
            && row["timed_out"] != true
            && row["cancelled"] != true
            && earendel_job::developer_jobs::guard_test_result(&row["profile"], row)["ok"] == true;
        checks.push((args, passed));
    }
    if checks.is_empty() {
        return;
    }
    let _lock = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let (Some(path), Some(root)) = (file(ctx, &key(dir)), identity(dir)) else {
        return;
    };
    let mut state = match load(&path) {
        Some(s) if s["root"] == root => s,
        None if path.exists() => return,
        _ => json!({"root":root,"history":[]}),
    };
    let mut proposed = None;
    for (args, passed) in checks {
        if Some(args) == suite(active(&state)) {
            state["last"] = json!({"passed":passed,"job":job});
        } else if Some(args) == suite(&state["pending"]) {
            if !passed {
                state["pending"] = Value::Null;
            } else if delivered && result["ok"] == true {
                state["pending"]["job"] = json!(job);
            }
        } else if passed && delivered && result["ok"] == true && proposed.is_none() {
            proposed = Some(json!({"profile":args.0,"path":args.1,"first":job,"job":job}));
        }
    }
    if state["pending"].is_null() {
        if let Some(p) = proposed {
            state["pending"] = p;
        }
    }
    if !active(&state).is_null() || !state["pending"].is_null() || path.exists() {
        let _ = save(&path, &mut state);
    }
}

/// The only production caller is a local native chat job with memory on.
/// Recheck the revision and directory identity even after a pending approval.
pub(crate) fn authorized(
    ctx: &Ctx,
    dir: &Path,
    gate: &'static dyn earendel_job::command_approval::CommandApprovals,
) -> Option<earendel_job::job_runner::ReviewedSuite> {
    let path = file(ctx, &key(dir))?;
    let state = load(&path)?;
    if state["automatic"] != true || !dsl::enabled(ctx).ok()? {
        return None;
    }
    let root = identity(dir)?;
    if state["root"] != root {
        return None;
    }
    let (profile, path_arg) = suite(active(&state))?;
    let token = state["token"].as_str()?.to_owned();
    let dir = dir.to_owned();
    let ctx = ctx.clone();
    Some(earendel_job::job_runner::ReviewedSuite {
        profile: profile.to_owned(),
        path: path_arg.to_owned(),
        gate,
        current: std::sync::Arc::new(move || {
            dsl::enabled(&ctx).unwrap_or(false)
                && identity(&dir).as_deref() == Some(&root)
                && load(&path).is_some_and(|s| s["token"] == token && s["automatic"] == true)
        }),
    })
}

pub(crate) fn hint(ctx: &Ctx, dir: &Path) -> String {
    if !dsl::enabled(ctx).unwrap_or(false) {
        return String::new();
    }
    let Some(state) = file(ctx, &key(dir)).and_then(|p| load(&p)) else {
        return String::new();
    };
    let Some((profile, path)) = suite(active(&state)) else {
        return String::new();
    };
    if state["automatic"] != true || identity(dir).is_none_or(|id| state["root"] != id) {
        return String::new();
    }
    let prior = if state["last"]["passed"] == false {
        " Its last observed run failed."
    } else {
        ""
    };
    let args = json!({"profile":profile,"path":path});
    format!("\nReviewed project skill: the host checks changed sources at finish with run_check {args} subject to permissions.{prior} Inspect current failures, fix their cause within scope and rerun. Respect read-only requests. Report only observed results.")
}

pub(super) fn answer_for(ctx: &Ctx, method: &str, rest: &str) -> (i64, Value) {
    let missing = (404, json!({"reason":"not_found"}));
    let parts: Vec<_> = rest.split('/').collect();
    let Some(path) = file(ctx, parts[0]) else {
        return missing;
    };
    let _lock = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let empty = json!({"history":[]});
    let mut state = load(&path).unwrap_or_else(|| empty.clone());
    let enabled = dsl::enabled(ctx).unwrap_or(false);
    if method == "GET" && parts.len() == 1 {
        return (200, if enabled { state } else { empty });
    }
    let [_, token, action] = parts.as_slice() else {
        return missing;
    };
    if method != "POST" {
        return missing;
    }
    let conflict = (409, json!({"reason":"review_again"}));
    if state["token"] != *token || !enabled {
        return conflict;
    }
    match *action {
        "forget" => {
            return if fs::remove_file(path).is_ok() {
                (200, empty)
            } else {
                conflict
            }
        }
        "dismiss" => state["pending"] = Value::Null,
        _ => {
            let item = if *action == "approve" {
                let p = state["pending"].take();
                if !p["first"].is_string() || !p["job"].is_string() || p["first"] == p["job"] {
                    return conflict;
                }
                p
            } else {
                let Some(i) = action
                    .strip_prefix("restore-")
                    .and_then(|n| n.parse::<usize>().ok())
                    .and_then(|n| n.checked_sub(1))
                else {
                    return missing;
                };
                state["history"][i].clone()
            };
            if suite(&item).is_none() || suite(active(&state)) == suite(&item) {
                return conflict;
            }
            if suite(&item) == suite(&state["pending"]) {
                state["pending"] = Value::Null;
            }
            state["history"].as_array_mut().unwrap().push(item);
            state["automatic"] = json!(true);
            state["last"] = Value::Null;
        }
    }
    if save(&path, &mut state).is_err() {
        return (500, json!({"reason":"unwritable"}));
    }
    (200, state)
}

#[cfg(test)]
mod tests {
    mod shell_transfer;
    use super::*;
    use earendel_sandbox::{HostConfig, Workspace};
    struct Temp(std::path::PathBuf);
    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn only_observed_successes_from_current_project_checks_count() {
        let temp = Temp(std::env::temp_dir().join(earendel_chat::store::new_id()));
        fs::create_dir(&temp.0).unwrap();
        let mut ctx = Ctx {
            learned_dir: Some(temp.0.join("skills").display().to_string()),
            home: temp.0.join("home"),
            ..Ctx::default()
        };
        let row = json!({"origin":"actor","phase":"check","profile":"python_test","path":"tests","ok":true,"exit_code":0,
            "stdout":"Ran 2 tests in 0.1s\nOK\nPRIVATE","stderr":"","timed_out":false,"cancelled":false});
        let send = |ctx: &Ctx, rows: Value| {
            observe(
                ctx,
                &temp.0,
                &earendel_chat::store::new_id(),
                &json!({"ok":true,"history":rows}),
                true,
            )
        };
        let path = file(&ctx, &key(&temp.0)).unwrap();
        for patch in [
            json!({"profile":"shell_test"}),
            json!({"origin":"previous"}),
            json!({"path":"../tests"}),
            json!({"path":"token.secret"}),
            json!({"timed_out":true}),
            json!({"cancelled":true}),
            json!({"exit_code":1}),
            json!({"ok":false}),
            json!({"stdout":"Ran 0 tests in 0.01s"}),
            json!({"stdout":"Ran 2 tests in 1.0s\nFAILED (failures=1)"}),
            json!({"stdout":"success"}),
        ] {
            let mut bad = row.clone();
            bad.as_object_mut()
                .unwrap()
                .extend(patch.as_object().unwrap().clone());
            send(&ctx, json!([bad]));
            assert!(!path.exists(), "{patch}");
        }
        let mut bad = row.clone();
        bad["ok"] = json!(false);
        send(&ctx, json!([row, bad]));
        assert!(!path.exists());
        ctx.switch = "0".into();
        send(&ctx, json!([row]));
        assert!(!path.exists());
        ctx.switch = "1".into();
        send(&ctx, json!([row]));
        assert!(!fs::read_to_string(path).unwrap().contains("PRIVATE"));
    }

    #[test]
    fn repeat_repair_proposes_a_private_review_before_use() {
        let temp = Temp(std::env::temp_dir().join(earendel_chat::store::new_id()));
        let mut ctx = Ctx {
            learned_dir: Some(temp.0.join("skills").display().to_string()),
            home: temp.0.join("home"),
            module_dir: Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../scripts"),
            today: "2026-12-15".into(),
            ..Ctx::default()
        };
        ctx.skills_dir = ctx.module_dir.join("developer-skills");
        let page = format!("{ROUTE}/experience/drafts");
        let get = || answer(&ctx, "GET", &page).1["drafts"].clone();
        let post = |draft: &Value, action: &str| {
            answer(
                &ctx,
                "POST",
                &format!("{page}/{}/{action}", draft["token"].as_str().unwrap()),
            )
            .0
        };
        let repair = |project: &str, path: &str, job: &str, success: bool| {
            let dir = temp.0.join(project);
            fs::create_dir_all(&dir).unwrap();
            let python = ["/opt/homebrew/bin/python3", "/usr/bin/python3"]
                .into_iter()
                .find(|p| Path::new(p).exists())
                .unwrap();
            let mut workspace = Workspace::new(
                &dir,
                &HostConfig {
                    python: python.into(),
                    support_dir: None,
                },
            )
            .unwrap();
            let mut check = |step: u64, contents: &str, ok: bool| {
                fs::write(dir.join(path), contents).unwrap();
                let mut row = workspace
                    .run("python_check", path, None, 15.)
                    .unwrap()
                    .to_json();
                assert_eq!(row["ok"], ok, "{row}");
                row["step"] = json!(step);
                row["phase"] = json!("check");
                row["origin"] = json!("actor");
                row["profile"] = json!("python_check");
                row["path"] = json!(path);
                row
            };
            let fail = check(1, "def confidential(a)\n    return a\n", false);
            assert!(fail.to_string().contains("SyntaxError"), "{fail}");
            let result = check(
                4,
                if success {
                    "def confidential(a):\n    return a\n"
                } else {
                    "def broken(\n"
                },
                success,
            );
            let rows = json!([fail,{"step":2,"phase":"tool","tool":"read_file","path":path,"ok":true},
                {"step":3,"phase":"tool","tool":"apply_edit","path":path,"ok":true,"changed":true},result]);
            observe(&ctx, &dir, job, &json!({"ok":true,"history":rows}), true);
        };
        repair("confidential-one", "private.py", "private-job-a", true);
        repair("confidential-one", "other.py", "private-job-b", true);
        assert_eq!(get(), json!([]));
        repair("confidential-two", "second.py", "private-job-b", true);
        assert_eq!(get(), json!([]));
        repair("confidential-two", "second.py", "private-job-c", true);
        let draft = get()[0].clone();
        assert_eq!(draft["projects"], 2);
        assert!(draft["body"].as_str().unwrap().contains("python_check"));
        assert!(dsl::in_use(&ctx).unwrap().is_empty());
        repair("confidential-three", "third.py", "private-job-d", false);
        assert_eq!(get(), json!([]));
        assert_eq!(post(&draft, "approve"), 409);
        repair("confidential-one", "again.py", "private-job-e", true);
        repair("confidential-two", "more.py", "private-job-f", true);
        let newer = get()[0].clone();
        assert_eq!(newer["setbacks"], 1);
        assert_ne!(newer["token"], draft["token"]);
        let content = fs::read_to_string(dsl::base(&ctx).unwrap().join("experience.json")).unwrap();
        for secret in [
            "confidential",
            "private",
            ".py",
            "return a",
            "/Users",
            "broken(",
        ] {
            assert!(!format!("{content}{newer}").contains(secret));
        }
        assert_eq!(post(&newer, "approve"), 200);
        assert_eq!(post(&newer, "approve"), 409);
        let skill =
            earendel_core::developer_skills::read_with(&ctx.skills_dir, &newer["name"], &ctx)
                .unwrap();
        assert_eq!(
            skill,
            dsl::skill_text(
                newer["description"].as_str().unwrap(),
                newer["body"].as_str().unwrap()
            )
        );
        supplied_to_another_job(&ctx, &temp.0.join("third-project"), &skill, Opening::Check);
        supplied_to_another_job(&ctx, &temp.0.join("inspection"), &skill, Opening::Batch);
        supplied_to_another_job(&ctx, &temp.0.join("read-first"), &skill, Opening::Read);
        assert!(dsl::archive(&ctx, newer["name"].as_str().unwrap()).unwrap());
        assert_eq!(get(), json!([]));
        assert!(dsl::restore(&ctx, newer["name"].as_str().unwrap()).unwrap());
    }

    enum Opening { Check, Batch, Read }

    fn supplied_to_another_job(ctx: &Ctx, dir: &Path, guide: &str, opening: Opening) {
        use earendel_job::job_runner as jr;
        fs::create_dir_all(dir).unwrap();
        fs::write(dir.join("rate.py"), "# Prices\n\ndef rate(x)\n    return x / 100\n").unwrap();
        let python = ["/opt/homebrew/bin/python3", "/usr/bin/python3"]
            .into_iter()
            .find(|p| Path::new(p).exists())
            .unwrap();
        let check =
            json!({"name":"run_check","arguments":{"profile":"python_check","path":"rate.py"}});
        let read = json!({"name":"read_file","arguments":{"path":"rate.py"}});
        let mut script = match opening {
            Opening::Batch => vec![json!([check, read])],
            Opening::Check => vec![check.clone(), read],
            Opening::Read => vec![read],
        };
        script.push(json!({"name":"apply_edit","arguments":{"path":"rate.py","old":"def rate(x)","new":"def rate(x):"}}));
        script.push(check);
        let (addr, server) = scripted_actor(script);
        let mut spec=jr::Spec::from_json(&json!({"request":"Repair the rate calculation module and preserve its behavior.","task":{"language":"python"},
            "project":dir,"model":"repair-replay","python":python,"scripts_dir":ctx.module_dir,
            "ollama_url":format!("http://{addr}"),"brief":false,"shell":true,"max_turns":6})).unwrap();
        spec.chat = Some("v1:repair:third".into());
        spec.extras.experience = Some(ctx.clone());
        let outcome =
            earendel_job::bridge::block_on(jr::run(&spec, &jr::Out::to(Box::new(io::sink()))));
        let _ = std::net::TcpStream::connect(addr);
        let requests = server.join().unwrap();
        let jr::Outcome::Result {
            result, transcript, ..
        } = outcome
        else {
            panic!("{}", outcome.to_line())
        };
        assert_eq!(result["ok"], true, "{}", result["history"]);
        let transcript = transcript.expect("the complete job transcript").to_string();
        for saved in [transcript, result["history"].to_string()] {
            assert!(!saved.contains("Inspect the flagged statement"), "{saved}");
        }
        let history = result["history"].as_array().unwrap();
        let step = |tool: &str| {
            history
                .iter()
                .find(|r| r["phase"] == "tool" && r["tool"] == tool)
                .unwrap()["step"]
                .as_i64()
                .unwrap()
        };
        assert_eq!(step("run_check"), if matches!(opening, Opening::Read) { 3 } else { 1 });
        let read_step = if matches!(opening, Opening::Check) { 2 } else { 1 };
        assert_eq!(step("read_file"), read_step);
        assert_eq!(step("apply_edit"), read_step + 1);
        assert_eq!(history.iter().filter(|r| r["phase"] == "check" && r["origin"] == "inspection"
            && r["path"] == "rate.py" && r["ok"] == false).count(),
            usize::from(matches!(opening, Opening::Read)), "{history:?}");
        let supplied: Vec<_> = requests
            .iter()
            .enumerate()
            .flat_map(|(i, messages)| {
                messages
                    .as_array()
                    .unwrap()
                    .iter()
                    .filter_map(move |message| {
                        message["content"]
                            .as_str()
                            .filter(|s| s.contains(guide.trim()))
                            .map(|_| (i, message["role"].clone()))
                    })
            })
            .collect();
        assert_eq!(supplied, vec![(1, json!("tool"))], "{}", result["history"]);
        assert!(history
            .iter()
            .any(|r| r["phase"] == "experience_guide" && r["step"] == 2));
        let check_message = requests[1]
            .as_array()
            .unwrap()
            .iter()
            .find(|m| {
                m["role"] == "tool"
                    && m["content"]
                        .as_str()
                        .is_some_and(|s| s.contains("SyntaxError"))
            })
            .unwrap();
        if matches!(opening, Opening::Read) {
            let body = check_message["content"].as_str().unwrap();
            assert!(body.replace(' ', "").contains(r#""python_error_line":3"#), "{body}");
            assert!(body.contains("existing input and output formats"), "{body}");
            assert!(!body.contains("Traceback (most recent call last)"));
        }
        assert!(check_message["content"]
            .as_str()
            .unwrap()
            .contains(guide.trim()));
        assert_eq!(
            result["history"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|r| r["phase"] == "experience_guide" && r["name"] == "repair-python-syntax")
                .count(),
            1
        );
        let journal = fs::read_dir(dir.join(earendel_job::journal::DIR))
            .unwrap()
            .flatten()
            .map(|f| f.path())
            .find(|p| p.extension().is_some_and(|e| e == "jsonl"))
            .unwrap();
        let log = fs::read_to_string(journal).unwrap();
        assert_eq!(
            log.lines()
                .filter(|s| s.contains("\"kind\":\"experience_guide\""))
                .count(),
            1
        );
        assert!(log
            .lines()
            .filter_map(|line| serde_json::from_str::<Value>(line).ok())
            .any(|r| r["kind"] == "experience_guide" && r["turn"] == 2));
        assert!(!log.contains("Inspect the flagged statement"));
    }

    struct Approval(bool);
    impl earendel_job::command_approval::CommandApprovals for Approval {
        fn ask(&self, words: &[String], _: &str, _: &str) -> earendel_job::command_approval::Ask {
            assert_eq!(words, ["run_check", "python_test", "spec"]);
            earendel_job::command_approval::Ask::Pending("check".into())
        }
        fn answer(&self, _: &str) -> Option<bool> {
            Some(self.0)
        }
        fn ask_outside(
            &self,
            _: &[String],
            _: &str,
            _: &str,
            _: &str,
        ) -> earendel_job::command_approval::Ask {
            panic!("no outside fallback")
        }
        fn withdraw(&self, _: &str) {}
    }

    fn scripted_actor(
        script: Vec<Value>,
    ) -> (std::net::SocketAddr, std::thread::JoinHandle<Vec<Value>>) {
        use std::io::{BufRead, BufReader, Read};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            let mut calls = script.into_iter();
            let mut requests = Vec::new();
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                stream
                    .set_read_timeout(Some(std::time::Duration::from_secs(5)))
                    .unwrap();
                let mut reader = BufReader::new(&stream);
                let mut start = String::new();
                if reader.read_line(&mut start).unwrap() == 0 {
                    return requests;
                }
                let mut n = 0;
                loop {
                    let mut line = String::new();
                    if reader.read_line(&mut line).unwrap() == 0 {
                        return requests;
                    }
                    if line == "\r\n" {
                        break;
                    }
                    if let Some(size) = line.to_lowercase().strip_prefix("content-length:") {
                        n = size.trim().parse().unwrap();
                    }
                }
                assert!(n <= 8 * 1024 * 1024);
                let mut data = vec![0; n];
                reader.read_exact(&mut data).unwrap();
                let chat = start.starts_with("POST /api/chat");

                let reply = if chat {
                    let req: Value = serde_json::from_slice(&data).unwrap();
                    requests.push(req["messages"].clone());
                    let call = calls.next().unwrap_or_else(||json!({"name":"finish","arguments":{"summary":"Updated the scale helper."}}));
                    let batch = match call {
                        Value::Array(calls) => calls,
                        single => vec![single],
                    };
                    let tools: Vec<_> = batch
                        .into_iter()
                        .map(|function| json!({"function":function}))
                        .collect();
                    let message = json!({"role":"assistant","content":"","tool_calls":tools});
                    if req["stream"] == false {
                        json!({"message":message,"done":true}).to_string()
                    } else {
                        format!(
                            "{}\n{}\n",
                            json!({"message":message,"done":false}),
                            json!({"message":{"role":"assistant","content":""},"done":true,"done_reason":"stop"})
                        )
                    }
                } else {
                    "{}".into()
                };
                write!(
                    stream,
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{reply}",
                    reply.len()
                )
                .unwrap();
            }
            requests
        });
        (addr, server)
    }

    #[test]
    fn native_job_histories_lead_to_review_and_honor_dismissal() {
        use earendel_job::job_runner as jr;
        let temp = Temp(std::env::temp_dir().join(earendel_chat::store::new_id()));
        let mut ctx = Ctx {
            learned_dir: Some(temp.0.join("skills").display().to_string()),
            home: temp.0.join("home"),
            module_dir: Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../scripts"),
            ..Ctx::default()
        };
        ctx.skills_dir = ctx.module_dir.join("developer-skills");
        let python = ["/opt/homebrew/bin/python3", "/usr/bin/python3"]
            .into_iter()
            .find(|p| Path::new(p).exists())
            .unwrap();
        let mut last = Value::Null;
        for (project, path) in [("alpha", "scale.py"), ("beta", "convert.py")] {
            let dir = temp.0.join(project);
            fs::create_dir_all(&dir).unwrap();
            fs::write(dir.join(path), "def scale(a)\n    return a * 2\n").unwrap();
            let check =
                json!({"name":"run_check","arguments":{"profile":"python_check","path":path}});
            let (addr, server) = scripted_actor(vec![
                check.clone(),
                json!({"name":"read_file","arguments":{"path":path}}),
                json!({"name":"apply_edit","arguments":{"path":path,"old":"def scale(a)","new":"def scale(a):"}}),
                check,
            ]);
            let mut spec = jr::Spec::from_json(&json!({"request":"Fix the syntax error in the Python scaling helper, checking the file before and after the edit.","task":{"language":"python"},
                "project":dir,"model":"repair-replay","python":python,"scripts_dir":ctx.module_dir,
                "ollama_url":format!("http://{addr}"),"brief":false,"shell":true,"max_turns":6})).unwrap();
            spec.chat = Some(format!("v1:repair:{project}"));
            let outcome =
                earendel_job::bridge::block_on(jr::run(&spec, &jr::Out::to(Box::new(io::sink()))));
            let _ = std::net::TcpStream::connect(addr);
            assert!(!server.join().unwrap().is_empty());
            let jr::Outcome::Result { result, .. } = outcome else {
                panic!("{}", outcome.to_line())
            };
            assert_eq!(
                fs::read_to_string(dir.join(path)).unwrap(),
                "def scale(a):\n    return a * 2\n",
                "{}",
                result["history"]
            );
            assert_eq!(result["ok"], true, "{}", result["history"]);
            observe(&ctx, &dir, project, &result, true);
            last = result;
        }
        let page = format!("{ROUTE}/experience/drafts");
        let drafts = answer(&ctx, "GET", &page).1;
        let d = &drafts["drafts"][0];
        assert_eq!(d["projects"], 2, "{}", last["history"]);
        assert!(d["body"].as_str().unwrap().contains("read_file"));
        assert!(d["body"].as_str().unwrap().contains("apply_edit"));
        let url = format!("{page}/{}/dismiss", d["token"].as_str().unwrap());
        assert_eq!(answer(&ctx, "POST", &url).0, 200);
        for project in ["alpha", "beta"] {
            observe(
                &ctx,
                &temp.0.join(project),
                &format!("later-{project}"),
                &last,
                true,
            );
        }
        assert_eq!(answer(&ctx, "GET", &page).1["drafts"], json!([]));
        assert!(dsl::in_use(&ctx).unwrap().is_empty());
    }

    // The model never calls run_check. A later finish must reuse the reviewed suite.
    fn repeat_in_job(ctx: &Ctx, dir: &Path, python: &str, allow: bool) {
        use earendel_job::job_runner as jr;
        let (addr, server) = scripted_actor(vec![
            json!({"name":"write_file","arguments":{"path":if allow {"scale.py"} else {"another.py"},"content":if allow {"def scale(x): return x * 6\n"} else {"def scale(x): return 6 * x\n"}}}),
        ]);
        let mut spec = jr::Spec::from_json(&json!({"request":"Add a new Python helper module with a scale function that multiplies its input by six.","task":{"language":"python"},
            "project":dir,"model":"suite-replay","python":python,"scripts_dir":Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../scripts"),
            "ollama_url":format!("http://{addr}"),"brief":false,"shell":true,"max_turns":6})).unwrap();
        spec.level = Some(if allow { "protected" } else { "ask" }.into());
        spec.extras.reviewed_suite = authorized(
            ctx,
            dir,
            if allow {
                &Approval(true)
            } else {
                &Approval(false)
            },
        );
        spec.extras.today = Some(hint(ctx, dir));
        let chat = format!("v1:qa:msg:{allow}");
        spec.chat = Some(chat.clone());
        let outcome =
            earendel_job::bridge::block_on(jr::run(&spec, &jr::Out::to(Box::new(io::sink()))));
        let jr::Outcome::Result { result, .. } = outcome else {
            panic!("{}", outcome.to_line())
        };
        assert!(
            dir.join(if allow { "scale.py" } else { "another.py" })
                .is_file(),
            "{}",
            result["history"]
        );
        let commands = earendel_job::journal::chat_commands(dir, &chat).unwrap();
        let runs: Vec<_> = commands
            .iter()
            .filter(|c| {
                c.profile.as_deref() == Some("python_test") && c.path.as_deref() == Some("spec")
            })
            .collect();
        assert_eq!(runs.len(), usize::from(allow), "{commands:?}");
        if allow {
            assert_eq!(runs[0].exit_code, Some(1));
            assert!(
                result["acceptance"]["facts"]
                    .as_array()
                    .is_some_and(|facts| facts
                        .iter()
                        .any(|f| f["what"] == "python_test spec" && f["ok"] == false)),
                "{}",
                result["acceptance"]
            );
        } else {
            assert!(
                result["acceptance"]["facts"]
                    .as_array()
                    .is_some_and(|facts| facts.iter().any(|f| f["what"] == "python_test spec"
                        && f["ok"] == false
                        && f["exit_code"].is_null())),
                "{}",
                result["acceptance"]
            );
            assert!(
                result["history"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|r| r["phase"] == "command_denied"),
                "{}",
                result["history"]
            );
        }
        // A job may stop before finish. Wake a waiting accept without leaking a thread.
        let _ = std::net::TcpStream::connect(addr);
        assert!(!server.join().unwrap().is_empty());
        observe(
            ctx,
            dir,
            &earendel_chat::store::new_id(),
            &result,
            result["ok"] == true,
        );
    }

    #[test]
    fn replay_real_project_then_regress_and_restore() {
        let temp = Temp(
            std::env::temp_dir().join(format!("check-skill-{}", earendel_chat::store::new_id())),
        );
        let ctx = Ctx {
            learned_dir: Some(temp.0.join("skills").display().to_string()),
            home: temp.0.join("home"),
            ..Ctx::default()
        };
        let dir = temp.0.join("project");
        fs::create_dir_all(dir.join("tests")).unwrap();
        fs::create_dir_all(dir.join("spec")).unwrap();
        let python = ["/opt/homebrew/bin/python3", "/usr/bin/python3"]
            .into_iter()
            .find(|p| Path::new(p).exists())
            .unwrap();
        let mut ws = Workspace::new(
            &dir,
            &HostConfig {
                python: python.into(),
                support_dir: None,
            },
        )
        .unwrap();
        let page = format!("{ROUTE}/checks/project/{}", key(&dir));
        let state = || answer(&ctx, "GET", &page).1;
        let change = |token: &Value, action: &str| {
            answer(
                &ctx,
                "POST",
                &format!("{page}/{}/{action}", token.as_str().unwrap()),
            )
            .0
        };
        let run = |ws: &mut Workspace, path: &str, expected: bool| {
            let mut row = ws.run("python_test", path, None, 15.).unwrap().to_json();
            assert_eq!(row["ok"], expected, "{row}");
            row["origin"] = json!("actor");
            row["phase"] = json!("check");
            row["profile"] = json!("python_test");
            row["path"] = json!(path);
            let result = json!({"ok":expected, "history":[row.clone(),row]});
            observe(
                &ctx,
                &dir,
                &earendel_chat::store::new_id(),
                &result,
                expected,
            );
        };
        let write = |path: &str, expected: i32| {
            fs::write(dir.join(path).join("test_units.py"),
            format!("import unittest\nclass Scale(unittest.TestCase):\n    def test_scale(self): self.assertEqual(4*6, {expected})\n")).unwrap()
        };
        write("spec", 24);
        run(&mut ws, "spec", true);
        let once = state();
        assert_eq!(once["pending"]["first"], once["pending"]["job"]);
        assert_eq!(
            change(&once["token"], "approve"),
            409,
            "two calls in one job are not independent replays"
        );
        assert!(hint(&ctx, &dir).is_empty());
        write("spec", 25);
        run(&mut ws, "spec", false);
        assert!(state()["pending"].is_null());
        write("spec", 24);
        run(&mut ws, "spec", true);
        run(&mut ws, "spec", true);
        assert_eq!(change(&once["token"], "approve"), 409);
        assert_eq!(change(&state()["token"], "approve"), 200);
        assert!(hint(&ctx, &dir).contains("python_test"));
        assert!(hint(&ctx, &temp.0).is_empty());
        write("spec", 25);
        repeat_in_job(&ctx, &dir, python, true);
        repeat_in_job(&ctx, &dir, python, false);
        assert_eq!(state()["last"]["passed"], false);
        assert!(hint(&ctx, &dir).contains("failed"));
        write("tests", 24);
        run(&mut ws, "tests", true);
        run(&mut ws, "tests", true);
        assert_eq!(change(&state()["token"], "approve"), 200);
        assert!(hint(&ctx, &dir).contains("tests"));
        assert_eq!(change(&state()["token"], "restore-1"), 200);
        assert_eq!(state()["history"][2]["path"], "spec");
        write("spec", 24);
        run(&mut ws, "spec", true);
        assert_eq!(state()["last"]["passed"], true);
        assert_eq!(change(&state()["token"], "forget"), 200);
        assert!(hint(&ctx, &dir).is_empty());
    }
}
