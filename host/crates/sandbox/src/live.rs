//! The sandboxed runs this host has in flight, so that a Quit, a crash or a Force Quit during a job
//! leaves no process running and no host file in the project (audit 2026-11-29: nothing swept them).
//!
//! Each run ([`crate::exec::Workspace::execute`]) is held here from its start to its end: its run
//! marker ([`crate::policy::run_marker`]), its process group and its workspace root. Two ways out:
//!
//! - a signal the host can catch (Quit through the app watch, SIGTERM, SIGINT, SIGHUP): [`end_all`]
//!   kills every run's group, sweeps every run's marker and removes the runs' host files, before the
//!   host ends the way the signal would have;
//! - a crash or a Force Quit (SIGKILL: no handler runs): each run is also written to the ledger
//!   ([`set_ledger`], one small file per run, with the host's pid). At the next start
//!   [`sweep_orphans`] takes every record whose host is gone, kills the processes that still carry its
//!   marker and removes the host files it left in that project.
//!
//! Only a run's own marker is ever swept: a process matches only when its sandbox allows that exact
//! marker (`sweep_marker`), so another Earendel's runs, the person's processes and broad sandboxes are
//! never touched; a record whose host is alive is left alone. A process group from a record is never
//! signalled (its id may belong to another program by then).

use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use serde_json::{json, Value};

struct Live {
    id: u64,
    marker: String,
    group: Option<i32>,
    root: String,
}

static LIVE: Mutex<(u64, Vec<Live>)> = Mutex::new((0, Vec::new()));
static LEDGER: OnceLock<PathBuf> = OnceLock::new();

fn live() -> std::sync::MutexGuard<'static, (u64, Vec<Live>)> {
    LIVE.lock().unwrap_or_else(|e| e.into_inner())
}

/// Where the runs are recorded for the next start (the host's own support folder). Unset (tests,
/// helpers), runs are held in memory only.
pub fn set_ledger(dir: PathBuf) {
    let _ = LEDGER.set(dir);
}

fn record_path(dir: &Path, marker: &str) -> PathBuf {
    dir.join(format!("{}.json", marker.trim_start_matches(crate::policy::RUN_MARKER_PREFIX)))
}

/// One run in flight ([`enter`]); dropping it ends it.
pub struct LiveRun(u64);

/// Hold the run whose profile carries `marker`, whose process group is `group`, in `root`.
pub fn enter(marker: &str, group: i32, root: &str) -> LiveRun {
    let run = register(marker, Some(group), root);
    let _ = record(marker, root);
    run
}

/// Record a managed service before it can start. If its host configured a
/// ledger and it cannot be written, do not launch an untraceable service.
/// A failed spawn drops this reservation in the usual way.
pub(crate) fn prepare_service(marker: &str, root: &str) -> std::io::Result<LiveRun> {
    let run = register(marker, None, root);
    record(marker, root)?;
    Ok(run)
}

impl LiveRun {
    pub(crate) fn started(&self, group: i32) {
        if let Some(run) = live().1.iter_mut().find(|r| r.id == self.0) {
            run.group = Some(group);
        }
    }
}

fn register(marker: &str, group: Option<i32>, root: &str) -> LiveRun {
    let id = {
        let mut st = live();
        st.0 += 1;
        let id = st.0;
        st.1.push(Live { id, marker: marker.to_string(), group, root: root.to_string() });
        id
    };
    LiveRun(id)
}

fn record(marker: &str, root: &str) -> std::io::Result<()> {
    let Some(dir) = LEDGER.get() else { return Ok(()) };
    let record = json!({"owner": std::process::id(), "marker": marker, "root": root});
    write_record(dir, &record_path(dir, marker), record.to_string().as_bytes())
}

/// The markers of the runs in flight in `root` (a run's own sweep spares the others: a command
/// beside it, a person's fenced terminal in the same project).
pub fn markers_in(root: &str) -> Vec<String> {
    live().1.iter().filter(|r| r.root == root).map(|r| r.marker.clone()).collect()
}

/// The record, private to this user, written whole (a temporary file renamed over it).
fn write_record(dir: &Path, path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
    std::fs::DirBuilder::new().recursive(true).mode(0o700).create(dir)?;
    let temporary = path.with_extension(format!("tmp-{}", crate::exec::uuid4_hex()));
    let mut file = std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&temporary)?;
    file.write_all(bytes)?;
    std::fs::rename(&temporary, path).inspect_err(|_| {
        let _ = std::fs::remove_file(&temporary);
    })
}

impl Drop for LiveRun {
    fn drop(&mut self) {
        let gone = {
            let mut st = live();
            let at = st.1.iter().position(|r| r.id == self.0);
            at.map(|at| st.1.remove(at))
        };
        if let (Some(run), Some(dir)) = (gone, LEDGER.get()) {
            let _ = std::fs::remove_file(record_path(dir, &run.marker));
        }
    }
}

/// The host is ending on a signal: kill every run's process group, sweep every run's marker and
/// remove the runs' host files and records. The number of runs ended.
pub fn end_all() -> usize {
    // Leave a launch in progress to the next start: its group is not known yet.
    let runs: Vec<(String, i32, String)> = live().1.iter().filter_map(|r| Some((r.marker.clone(), r.group?, r.root.clone()))).collect();
    end_runs(&runs);
    runs.len()
}

/// [`end_all`] for these runs: (marker, process group, root).
fn end_runs(runs: &[(String, i32, String)]) {
    for (marker, group, _) in runs {
        if let Some(pid) = rustix::process::Pid::from_raw(*group) {
            let _ = rustix::process::kill_process_group(pid, rustix::process::Signal::KILL);
        }
        crate::sweep::sweep_marker(marker);
    }
    for (marker, _, root) in runs {
        clean_root(Path::new(root));
        if let Some(dir) = LEDGER.get() {
            let _ = std::fs::remove_file(record_path(dir, marker));
        }
    }
}

/// What [`sweep_orphans`] did.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Swept {
    /// Records of a host that is gone.
    pub orphans: usize,
    /// Projects whose leftover host files were removed.
    pub roots: Vec<String>,
}

/// At the host's start: every record in the ledger whose host (`owner`) is not `alive` is a run a
/// crash or a Force Quit left behind: `kill(marker)` ends what still carries its marker, its
/// project's leftover host files are removed ([`clean_root`], unless a live host still runs there)
/// and the record goes. A record of a live host stays.
pub fn sweep_orphans(dir: &Path, alive: &dyn Fn(i32) -> bool, kill: &dyn Fn(&str)) -> Swept {
    let mut out = Swept::default();
    let Ok(entries) = std::fs::read_dir(dir) else { return out };
    let mut records: Vec<(PathBuf, Value)> = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) != Some("json") {
            continue;
        }
        match std::fs::read(&path).ok().and_then(|raw| serde_json::from_slice::<Value>(&raw).ok()) {
            Some(record) => records.push((path, record)),
            None => {
                let _ = std::fs::remove_file(&path);
            }
        }
    }
    let owner = |r: &Value| r["owner"].as_i64().and_then(|p| i32::try_from(p).ok());
    // A project a live host runs in (another host's record, or a run this host started meanwhile)
    // keeps its files.
    let mut busy: Vec<String> = records.iter().filter(|(_, r)| owner(r).is_some_and(alive)).filter_map(|(_, r)| r["root"].as_str().map(str::to_string)).collect();
    busy.extend(live().1.iter().map(|r| r.root.clone()));
    let mut swept = Vec::new();
    for (path, record) in &records {
        if owner(record).is_some_and(alive) {
            continue;
        }
        out.orphans += 1;
        if let Some(marker) = record["marker"].as_str().filter(|m| crate::policy::policy_marker(&format!("(allow mach-lookup (global-name \"{m}\"))")).is_some()) {
            kill(marker);
        }
        swept.push(path);
        if let Some(root) = record["root"].as_str().filter(|root| !out.roots.iter().any(|r| r == *root)) {
            out.roots.push(root.to_string());
        }
    }
    // Both services can still be using the same project's scratch files.
    // Complete every marker sweep before cleaning even the first root.
    busy.extend(live().1.iter().map(|r| r.root.clone()));
    out.roots.retain(|root| !busy.contains(root));
    for root in &out.roots {
        clean_root(Path::new(root));
    }
    for path in swept {
        let _ = std::fs::remove_file(path);
    }
    out
}

/// [`sweep_orphans`] on the ledger [`set_ledger`] named, against the real process table.
pub fn sweep_orphans_now() -> Swept {
    let Some(dir) = LEDGER.get() else { return Swept::default() };
    let own = std::process::id() as i32;
    // A pid that answers (or refuses: another user's) is alive: such a record is left alone, so a
    // reused pid can only spare a leftover, never sweep a live host's run.
    let alive = |pid: i32| {
        pid == own
            || rustix::process::Pid::from_raw(pid).is_some_and(|p| match rustix::process::test_kill_process(p) {
                Ok(()) => true,
                Err(e) => e == rustix::io::Errno::PERM,
            })
    };
    sweep_orphans(dir, &alive, &|marker| {
        crate::sweep::sweep_marker(marker);
    })
}

/// A run's own host files in `root`, by their exact names: `.earendel/policy-<32 hex>` (the profile),
/// `.earendel/bin-<32 hex>` (the shell's tools) and `.earendel-tmp/<32 hex>` (its private home and
/// temporary folder). A link is removed as a link, never followed; nothing else is touched.
pub fn clean_root(root: &Path) {
    let run_name = |name: &str, prefix: &str| name.strip_prefix(prefix).is_some_and(|hex| hex.len() == 32 && hex.bytes().all(|b| b.is_ascii_hexdigit()));
    for (folder, prefixes) in [(".earendel", &["policy-", "bin-"][..]), (".earendel-tmp", &[""][..])] {
        let dir = root.join(folder);
        if std::fs::symlink_metadata(&dir).map(|m| !m.is_dir()).unwrap_or(true) {
            continue;
        }
        let Ok(entries) = std::fs::read_dir(&dir) else { continue };
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if !prefixes.iter().any(|p| run_name(&name, p)) {
                continue;
            }
            let path = entry.path();
            match std::fs::symlink_metadata(&path) {
                Ok(m) if m.is_dir() => {
                    let _ = std::fs::remove_dir_all(&path);
                }
                Ok(_) => {
                    let _ = std::fs::remove_file(&path);
                }
                Err(_) => {}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("earendel-live-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    const HEX: &str = "0123456789abcdef0123456789abcdef";

    fn project(root: &Path) {
        for dir in [".earendel", ".earendel-tmp", "src"] {
            std::fs::create_dir_all(root.join(dir)).unwrap();
        }
        std::fs::write(root.join(format!(".earendel/policy-{HEX}")), "(version 1)").unwrap();
        std::fs::create_dir_all(root.join(format!(".earendel/bin-{HEX}"))).unwrap();
        std::fs::create_dir_all(root.join(format!(".earendel-tmp/{HEX}/home"))).unwrap();
        std::fs::write(root.join(".earendel/settings.json"), "{}").unwrap();
        std::fs::create_dir_all(root.join(".earendel-tmp/data-stages")).unwrap();
        std::fs::write(root.join("src/main.rs"), "fn main() {}").unwrap();
    }

    /// The host files of a run are removed by their exact names; the project's own files, the
    /// workspace's settings and other temporary folders stay, and a link is never followed.
    #[test]
    fn a_run_s_leftover_host_files_are_removed_and_nothing_else() {
        let root = scratch("clean");
        project(&root);
        let outside = scratch("clean-outside");
        std::fs::write(outside.join("keep"), "keep").unwrap();
        std::os::unix::fs::symlink(&outside, root.join(format!(".earendel-tmp/{}", HEX.replace('0', "f")))).unwrap();
        clean_root(&root);
        assert!(!root.join(format!(".earendel/policy-{HEX}")).exists());
        assert!(!root.join(format!(".earendel/bin-{HEX}")).exists());
        assert!(!root.join(format!(".earendel-tmp/{HEX}")).exists());
        assert!(root.join(".earendel/settings.json").exists() && root.join(".earendel-tmp/data-stages").exists());
        assert!(root.join("src/main.rs").exists());
        assert_eq!(std::fs::read_to_string(outside.join("keep")).unwrap(), "keep", "a link is removed, never followed");
    }

    /// Audit 2026-11-29: a crash or a Force Quit during a job left its processes running and its host
    /// files in the project. At the next start every record of a host that is gone is swept (its
    /// marker, its project's files); a record of a host still alive, and its project, are left alone.
    #[test]
    fn the_next_start_sweeps_only_the_runs_of_a_host_that_is_gone() {
        let ledger = scratch("ledger");
        let (dead_root, live_root) = (scratch("dead-root"), scratch("live-root"));
        project(&dead_root);
        project(&live_root);
        let marker = |hex: &str| format!("{}{hex}", crate::policy::RUN_MARKER_PREFIX);
        let write = |name: &str, owner: i32, marker: &str, root: &Path| {
            std::fs::write(ledger.join(name), json!({"owner": owner, "marker": marker, "root": root.to_string_lossy()}).to_string()).unwrap();
        };
        let (gone, alive_marker) = (marker(&"a".repeat(32)), marker(&"b".repeat(32)));
        write("a.json", 41, &gone, &dead_root);
        write("b.json", 42, &alive_marker, &live_root);
        std::fs::write(ledger.join("broken.json"), "{").unwrap();
        let killed = RefCell::new(Vec::new());
        let swept = sweep_orphans(&ledger, &|pid| pid == 42, &|m| killed.borrow_mut().push(m.to_string()));
        assert_eq!(swept, Swept { orphans: 1, roots: vec![dead_root.to_string_lossy().into_owned()] });
        assert_eq!(*killed.borrow(), vec![gone]);
        assert!(!dead_root.join(format!(".earendel/policy-{HEX}")).exists());
        assert!(live_root.join(format!(".earendel/policy-{HEX}")).exists(), "a live host's project is left alone");
        assert!(!ledger.join("a.json").exists() && ledger.join("b.json").exists() && !ledger.join("broken.json").exists());
        // A project this host has a run in meanwhile keeps its files, though the record is swept.
        project(&dead_root);
        let run = enter(&marker(&"e".repeat(32)), i32::MAX, &dead_root.to_string_lossy());
        write("d.json", 44, &marker(&"f".repeat(32)), &dead_root);
        let swept = sweep_orphans(&ledger, &|pid| pid == 42, &|_| {});
        drop(run);
        assert_eq!(swept, Swept { orphans: 1, roots: vec![] });
        assert!(dead_root.join(format!(".earendel/policy-{HEX}")).exists());
        // A record that names something that is not a run marker kills nothing.
        write("c.json", 43, "com.apple.something", &dead_root);
        killed.borrow_mut().clear();
        sweep_orphans(&ledger, &|pid| pid == 42, &|m| killed.borrow_mut().push(m.to_string()));
        assert!(killed.borrow().is_empty());
    }

    #[test]
    fn both_service_markers_are_swept_before_removing_shared_scratch() {
        let ledger = scratch("pair-ledger");
        let root = scratch("pair-project");
        project(&root);
        for hex in ["a", "b"] {
            let marker = format!("{}{}", crate::policy::RUN_MARKER_PREFIX, hex.repeat(32));
            let record = json!({"owner": 41, "marker": marker, "root": root});
            write_record(&ledger, &record_path(&ledger, &marker), record.to_string().as_bytes()).unwrap();
        }
        let scratch_file = root.join(format!(".earendel/policy-{HEX}"));
        let seen = RefCell::new(Vec::new());
        let swept = sweep_orphans(&ledger, &|_| false, &|marker| {
            assert!(scratch_file.is_file(), "another service can still be using this project");
            seen.borrow_mut().push(marker.to_string());
        });
        assert_eq!(seen.borrow().len(), 2);
        assert_eq!(swept.orphans, 2);
        assert_eq!(swept.roots.len(), 1);
        assert!(!scratch_file.exists());
        assert!(root.join("src/main.rs").exists());
    }

    /// On a signal the host ends a run: its whole process group, and its host files in the project.
    #[test]
    fn a_signal_ends_a_run_s_process_group_and_its_host_files() {
        use std::os::unix::process::CommandExt;
        let root = scratch("end");
        project(&root);
        let mut child = std::process::Command::new("/bin/sh").args(["-c", "/bin/sleep 30 & /bin/sleep 30; wait"]).process_group(0).spawn().unwrap();
        let group = child.id() as i32;
        std::thread::sleep(std::time::Duration::from_millis(200));
        let marker = format!("{}{}", crate::policy::RUN_MARKER_PREFIX, "d".repeat(32));
        end_runs(&[(marker, group, root.to_string_lossy().into_owned())]);
        let status = child.wait().unwrap();
        assert!(!status.success(), "{status:?}");
        // ESRCH, or EPERM for a group whose members are all gone (Darwin, exec.rs killpg_outcome).
        let probe = rustix::process::test_kill_process_group(rustix::process::Pid::from_raw(group).unwrap());
        assert!(probe.is_err(), "no member of the group is left");
        assert!(!root.join(format!(".earendel/policy-{HEX}")).exists() && root.join("src/main.rs").exists());
    }

    /// A run is held from enter to drop; end_all ends every run held.
    #[test]
    fn runs_are_held_until_they_end() {
        let marker = format!("{}{}", crate::policy::RUN_MARKER_PREFIX, "c".repeat(32));
        let held = |marker: &str| live().1.iter().any(|r| r.marker == marker && r.root == "/nonexistent-earendel-root");
        let run = enter(&marker, i32::MAX, "/nonexistent-earendel-root");
        assert!(held(&marker));
        drop(run);
        assert!(!held(&marker));
    }
}
