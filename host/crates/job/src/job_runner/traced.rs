use crate::jobs_host::{Workspace, JR};
use crate::jobs_py::s;
use crate::pyshared::Fut;
use serde_json::{json, Map, Value};
use std::io::Write;
use std::path::Path;
use std::sync::{Arc, Mutex};

/// Parity tooling: every workspace call the job makes (the methods Python calls, not attribute
/// reads), with its first argument and its result, as JSON lines (`trace` in the spec).
pub struct Traced<'w> {
    inner: Box<dyn Workspace + 'w>,
    log: Arc<Mutex<std::fs::File>>,
}

/// Calls whose Python return value the job ignores (the Rust trait returns nothing).
const NO_RESULT: [&str; 6] = ["write_file", "rollback_file", "write_output", "remove_output", "package_app", "write_memory"];

impl<'w> Traced<'w> {
    pub fn new(inner: Box<dyn Workspace + 'w>, log: Arc<Mutex<std::fs::File>>) -> Traced<'w> {
        Traced { inner, log }
    }

    pub fn note(log: &Mutex<std::fs::File>, call: &str, key: Value, outcome: &JR<Value>) {
        let mut entry = Map::new();
        entry.insert("call".into(), s(call));
        entry.insert("key".into(), key);
        match outcome {
            Ok(v) => entry.insert("result".into(), if NO_RESULT.contains(&call) { Value::Null } else { v.clone() }),
            Err(e) => entry.insert("raised".into(), json!([e.type_name(), e.message()])),
        };
        let mut file = log.lock().unwrap_or_else(|e| e.into_inner());
        let _ = writeln!(file, "{}", Value::Object(entry));
    }

    fn rec<T: Clone + Into<Value>>(&self, call: &str, key: Value, outcome: JR<T>) -> JR<T> {
        let shown = outcome.clone().map(Into::into);
        Traced::note(&self.log, call, key, &shown);
        outcome
    }
}

fn unit(outcome: JR<()>) -> JR<Value> {
    outcome.map(|()| Value::Null)
}

impl Workspace for Traced<'_> {
    fn has(&self, name: &str) -> bool {
        self.inner.has(name)
    }
    fn start_interactive_shell(&self, line: &str, timeout: f64) -> JR<Option<std::sync::Arc<dyn crate::jobs_host::Background>>> {
        self.inner.start_interactive_shell(line, timeout)
    }
    fn start_shell(&self, line: &str, timeout: f64, stdin: Option<Vec<u8>>) -> JR<Option<std::sync::Arc<dyn crate::jobs_host::Background>>> {
        self.inner.start_shell(line, timeout, stdin)
    }
    fn start_shell_idle(&self, line: &str, timeout: f64, stdin: Option<Vec<u8>>, idle_s: f64) -> JR<Option<std::sync::Arc<dyn crate::jobs_host::Background>>> {
        self.inner.start_shell_idle(line, timeout, stdin, idle_s)
    }
    fn prepare_background<'a>(&'a self, line: &'a str) -> Fut<'a, JR<()>> {
        self.inner.prepare_background(line)
    }
    fn root(&self) -> JR<Option<String>> {
        self.inner.root()
    }
    fn list_files(&self) -> JR<Value> {
        self.rec("list_files", Value::Null, self.inner.list_files())
    }
    fn read_file(&self, path: &Value) -> JR<Value> {
        self.rec("read_file", path.clone(), self.inner.read_file(path))
    }
    fn write_file(&self, path: &Value, text: &Value) -> JR<()> {
        self.rec("write_file", path.clone(), unit(self.inner.write_file(path, text))).map(|_| ())
    }
    fn rollback_file(&self, path: &Value) -> JR<()> {
        self.rec("rollback_file", path.clone(), unit(self.inner.rollback_file(path))).map(|_| ())
    }
    fn delete_file(&self, path: &Value) -> JR<Value> {
        self.rec("delete_file", path.clone(), self.inner.delete_file(path))
    }
    fn read_output(&self, path: &Value, limit: usize) -> JR<Value> {
        self.rec("read_output", path.clone(), self.inner.read_output(path, limit))
    }
    fn read_output_bytes(&self, path: &str, limit: usize) -> JR<Option<Vec<u8>>> {
        self.inner.read_output_bytes(path, limit)
    }
    fn parts(&self, path: &Value) -> JR<()> {
        self.inner.parts(path)
    }
    fn lock(&self) -> JR<()> {
        self.inner.lock()
    }
    fn unlock(&self) -> JR<()> {
        self.inner.unlock()
    }
    fn running(&self) -> JR<bool> {
        self.inner.running()
    }
    fn prerequisites(&self) -> JR<Value> {
        self.rec("prerequisites", Value::Null, self.inner.prerequisites())
    }
    fn commands(&self) -> JR<Value> {
        self.rec("commands", Value::Null, self.inner.commands())
    }
    fn check_identity(&self, profile: &Value, path: &Value) -> JR<Value> {
        self.rec("check_identity", profile.clone(), self.inner.check_identity(profile, path))
    }
    fn run<'a>(&'a self, profile: Value, path: Value, cancel: Value, timeout: Value) -> Fut<'a, JR<Value>> {
        Box::pin(async move {
            let key = profile.clone();
            let outcome = self.inner.run(profile, path, cancel, timeout).await;
            self.rec("run", key, outcome)
        })
    }
    fn run_command<'a>(&'a self, argv: Value, cancel: Option<Value>, timeout: Value, stdin: Option<Value>) -> Fut<'a, JR<Value>> {
        Box::pin(async move {
            let key = argv.clone();
            let outcome = self.inner.run_command(argv, cancel, timeout, stdin).await;
            self.rec("run_command", key, outcome)
        })
    }
    fn run_command_in<'a>(&'a self, argv: Value, cancel: Option<Value>, timeout: Value, stdin: Option<Value>, cwd: String) -> Fut<'a, JR<Value>> {
        Box::pin(async move {
            let key = argv.clone();
            let outcome = self.inner.run_command_in(argv, cancel, timeout, stdin, cwd).await;
            self.rec("run_command", key, outcome)
        })
    }
    fn run_shell<'a>(&'a self, line: Value, cancel: Value, timeout: Value, stdin: Value) -> Fut<'a, JR<Value>> {
        Box::pin(async move {
            let key = line.clone();
            let outcome = self.inner.run_shell(line, cancel, timeout, stdin).await;
            self.rec("run_shell", key, outcome)
        })
    }
    fn terminal(&self) -> String {
        self.inner.terminal()
    }
    fn run_shell_open<'a>(&'a self, line: Value, cancel: Value, timeout: Value, stdin: Value) -> Fut<'a, JR<Value>> {
        Box::pin(async move {
            let key = line.clone();
            let outcome = self.inner.run_shell_open(line, cancel, timeout, stdin).await;
            self.rec("run_shell_open", key, outcome)
        })
    }
    fn list_other_files(&self) -> JR<Value> {
        self.inner.list_other_files()
    }
    fn observe_app<'a>(&'a self, seconds: Value, keys: Value, cancel: Value, screen: Value, screen_after: Value) -> Fut<'a, JR<Value>> {
        Box::pin(async move {
            let key = seconds.clone();
            let outcome = self.inner.observe_app(seconds, keys, cancel, screen, screen_after).await;
            self.rec("observe_app", key, outcome)
        })
    }
    fn check_web<'a>(&'a self, path: Value, steps: Value, cancel: Value, print: bool) -> Fut<'a, JR<Value>> {
        Box::pin(async move {
            let key = path.clone();
            let outcome = self.inner.check_web(path, steps, cancel, print).await;
            self.rec("check_web", key, outcome)
        })
    }
    fn remove_output(&self, path: &str) -> JR<()> {
        self.rec("remove_output", s(path), unit(self.inner.remove_output(path))).map(|_| ())
    }
    fn write_output(&self, path: &str, data: &Value) -> JR<()> {
        self.rec("write_output", s(path), unit(self.inner.write_output(path, data))).map(|_| ())
    }
    fn remove_stray_outputs(&self) -> JR<Value> {
        self.rec("remove_stray_outputs", Value::Null, self.inner.remove_stray_outputs())
    }
    fn bring_libraries(&self) -> JR<Value> {
        self.rec("bring_libraries", Value::Null, self.inner.bring_libraries())
    }
    fn install_package(&self, name: &Value, ecosystem: &Value) -> JR<Value> {
        self.rec("install_package", name.clone(), self.inner.install_package(name, ecosystem))
    }
    fn package_app(&self) -> JR<()> {
        self.rec("package_app", Value::Null, unit(self.inner.package_app())).map(|_| ())
    }
    fn package_swift_app(&self, files: Vec<(String, String)>) -> Fut<'_, JR<Value>> {
        self.inner.package_swift_app(files)
    }
    fn export_declared_archive(&self, name: &str, digest: &str) -> JR<(Value, bool)> {
        self.inner.export_declared_archive(name, digest)
    }
    fn export_zip(&self) -> JR<Value> {
        self.rec("export_zip", Value::Null, self.inner.export_zip())
    }
    fn read_memory(&self) -> JR<Value> {
        self.rec("read_memory", Value::Null, self.inner.read_memory())
    }
    fn write_memory(&self, text: &str) -> JR<()> {
        self.rec("write_memory", s(text), unit(self.inner.write_memory(text))).map(|_| ())
    }
    fn read_recipe(&self) -> JR<Option<Value>> {
        self.inner.read_recipe()
    }
    fn agent_instructions(&self) -> Vec<(&'static str, String)> {
        self.inner.agent_instructions()
    }
    fn run_recipe<'a>(&'a self, step: Value, cancel: Value, timeout: Value) -> Fut<'a, JR<Value>> {
        Box::pin(async move {
            let key = step.clone();
            let outcome = self.inner.run_recipe(step, cancel, timeout).await;
            self.rec("run_recipe", key, outcome)
        })
    }
    fn data_inspect(&self, data_id: &Value) -> JR<Value> {
        self.inner.data_inspect(data_id)
    }
    fn discard_migration(&self, stage: &Value) -> JR<()> {
        self.inner.discard_migration(stage)
    }
    fn promote_migration(&self, stage: &Value, cancel: Value) -> JR<Value> {
        self.inner.promote_migration(stage, cancel)
    }
    fn recover_migration_promotion(&self, stage: &Value) -> JR<Value> {
        self.inner.recover_migration_promotion(stage)
    }
    fn stage_migration<'a>(&'a self, data_id: Value, version: Value, path: Value, cancel: Value, timeout: Value) -> Fut<'a, JR<Value>> {
        self.inner.stage_migration(data_id, version, path, cancel, timeout)
    }
    fn open_fresh<'a>(&'a self, root: &'a Path) -> Fut<'a, JR<Box<dyn Workspace + 'a>>> {
        Box::pin(async move {
            let fresh = self.inner.open_fresh(root).await;
            Traced::note(&self.log, "__init__", s(&root.to_string_lossy()), &fresh.as_ref().map(|_| Value::Null).map_err(Clone::clone));
            Ok(Box::new(Traced::new(fresh?, self.log.clone())) as Box<dyn Workspace + 'a>)
        })
    }
}
