//! Test isolation for the verification crate (STATE "Open problems"): under
//! `EARENDEL_TEST_ISOLATION=1` the default reports folder, report writes, a run's folder and the
//! export's source refuse the real `~/Library/Application Support/Earendel/Verification` before
//! any file operation; scratch paths work.

use earendel_data::pyjson::Val;
use earendel_host::resident_model::io::{self, PyResult};
use earendel_verify::rt::{Res, Turn};
use earendel_verify::runner::{Backend, Diagnostics, Runner, RunnerRef};
use earendel_verify::{export, report};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

static ENV: Mutex<()> = Mutex::new(());

fn real() -> PathBuf {
    pycompat::isolation::account_home().expect("account home").join("Library/Application Support/Earendel/Verification")
}

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("earendel-isolation-verify-{name}-{}", io::uuid4_hex()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn isolated() -> std::sync::MutexGuard<'static, ()> {
    let guard = ENV.lock().unwrap_or_else(|p| p.into_inner());
    std::env::set_var("EARENDEL_TEST_ISOLATION", "1");
    guard
}

#[test]
fn default_reports_folder() {
    let _env = isolated();
    let saved = std::env::var_os("HOME");
    std::env::set_var("HOME", pycompat::isolation::account_home().unwrap());
    let refused = std::panic::catch_unwind(report::directory).is_err();
    let home = scratch("home");
    std::env::set_var("HOME", &home);
    let accepted = report::directory();
    match saved {
        Some(h) => std::env::set_var("HOME", h),
        None => std::env::remove_var("HOME"),
    }
    assert!(refused, "the real Verification folder was not refused");
    assert_eq!(accepted, home.join("Library/Application Support/Earendel/Verification"));
}

#[test]
fn report_writes() {
    let _env = isolated();
    let refused = report::atomic(&real().join("0".repeat(32)).join("report.json"), b"{}");
    assert!(refused.is_err_and(|e| e.is("PermissionError")));
    let path = scratch("atomic").join("run/report.json");
    report::atomic(&path, b"{}").unwrap();
    assert_eq!(std::fs::read(&path).unwrap(), b"{}");
}

struct NoStore;

impl export::DiagnosticsExport for NoStore {
    fn export(&self, _destination: &Path, _run_id: &str) -> PyResult<()> {
        Ok(())
    }
}

#[test]
fn export_source() {
    let _env = isolated();
    let run = Val::Str("a".repeat(32));
    let destination = scratch("export").join("out.zip");
    let refused = export::export_run(&run, &destination, Some(&real()), &NoStore);
    assert!(refused.is_err_and(|e| e.is("PermissionError")));
    // A scratch root passes the guard (and then has no such run).
    let missing = export::export_run(&run, &destination, Some(&scratch("export-root")), &NoStore);
    assert!(missing.is_err_and(|e| e.is("FileNotFoundError")));
}

struct Idle;

impl Backend for Idle {
    fn busy(&self) -> PyResult<bool> {
        Ok(false)
    }
    fn unsafe_value(&self) -> PyResult<Val> {
        Ok(Val::Bool(false))
    }
    fn set_defer_lease(&self, _on: bool) -> PyResult<()> {
        Ok(())
    }
    fn available(&self, _auth: &Val, _t: &mut Turn) -> Res<Val> {
        Ok(Val::Bool(true))
    }
    fn comparison(&self, _t: &mut Turn) -> Res<Option<Val>> {
        Ok(None)
    }
    fn open(&self, _auth: &Val, _run_id: &str, _t: &mut Turn) -> Res<()> {
        Ok(())
    }
    fn execute(&self, _case: &Val, _runner: &dyn RunnerRef, _timeout: &Val, _t: &mut Turn) -> Res<Val> {
        Ok(Val::Dict(vec![]))
    }
    fn stop(&self, _t: &mut Turn) -> Res<Val> {
        Ok(Val::Bool(true))
    }
    fn release_resources(&self, _t: &mut Turn) -> Res<Val> {
        Ok(Val::Bool(true))
    }
    fn close(&self, _t: &mut Turn) -> Res<Val> {
        Ok(Val::Bool(true))
    }
}

struct Quiet;

impl Diagnostics for Quiet {
    fn identifiers(&self) -> PyResult<Val> {
        Ok(Val::Dict(vec![]))
    }
    fn sample(&self, _model: &str) -> PyResult<Val> {
        Ok(Val::Dict(vec![]))
    }
    fn emit(&self, _event: Val) -> PyResult<()> {
        Ok(())
    }
    fn session(&self) -> PyResult<Val> {
        Ok(Val::Str("s".into()))
    }
}

fn runner(root: PathBuf) -> Arc<Runner> {
    let suite = io::value_to_val(&serde_json::json!({"version": "fixture", "budget_seconds": 3, "cases": [{"id": "ok", "timeout": 1}]}));
    let allowed = || io::value_to_val(&serde_json::json!({"allowed": true}));
    Runner::with_admission(Arc::new(Idle), Some(root), Some(suite), Arc::new(Quiet), Box::new(allowed))
}

#[test]
fn run_folder() {
    let _env = isolated();
    let refused = runner(real()).start(&Val::Dict(vec![]), &Val::Str("w".into()), &Val::Null);
    assert!(matches!(refused, Err(earendel_verify::rt::Raise::Exc(ref e)) if e.is("PermissionError")), "{refused:?}");
    let root = scratch("run");
    let r = runner(root.clone());
    let (code, _) = r.start(&Val::Dict(vec![]), &Val::Str("w".into()), &Val::Null).map_err(|_| ()).unwrap();
    assert_eq!(code, 202);
    r.join();
    assert!(std::fs::read_dir(&root).unwrap().count() == 1);
}

/// An isolated host (`EARENDEL_SUPPORT_DIR` set) keeps its verification reports in its own support
/// folder, even with the person's real HOME: it neither writes the real reports folder nor stops at
/// start on the guard.
#[test]
fn an_isolated_hosts_reports_stay_in_its_support_folder() {
    let _env = isolated();
    let saved = std::env::var_os("HOME");
    std::env::set_var("HOME", pycompat::isolation::account_home().unwrap());
    let support = scratch("support");
    std::env::set_var("EARENDEL_SUPPORT_DIR", &support);
    let dir = std::panic::catch_unwind(report::directory);
    std::env::remove_var("EARENDEL_SUPPORT_DIR");
    match saved {
        Some(h) => std::env::set_var("HOME", h),
        None => std::env::remove_var("HOME"),
    }
    assert_eq!(dir.ok(), Some(support.join("Verification")));
    let _ = std::fs::remove_dir_all(&support);
}
