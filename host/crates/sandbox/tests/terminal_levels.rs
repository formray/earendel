//! The terminal levels, for real (founder decision 2026-11-26): in the protected terminal a job's
//! commands work as on any Mac inside the project (writes anywhere in it, one Python, any usual
//! program) and stay closed outside. Open protects existing shared scratch entries. A workspace nobody
//! set keeps the strict rules (workspace_tests.rs).

use earendel_sandbox::runs::{Argv, Input};
use earendel_sandbox::terminal::Terminal;
use earendel_sandbox::workspace::{HostConfig, Kind, Workspace};
use std::path::{Path, PathBuf};

struct Temp(PathBuf);

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A project folder and, beside it, a folder that is outside the project.
fn project(level: Terminal) -> (Temp, PathBuf, Workspace) {
    static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let next = NEXT.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    let id = format!("{:x}-{}-{next}", std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos(), std::process::id());
    let top = std::env::temp_dir().join(format!("earendel-levels-{id}"));
    std::fs::create_dir_all(top.join("project")).unwrap();
    std::fs::create_dir_all(top.join("outside")).unwrap();
    let top = top.canonicalize().unwrap();
    std::fs::write(top.join("outside/secret.txt"), "not for the job\n").unwrap();
    let python = ["/opt/homebrew/bin/python3", "/usr/bin/python3"].iter().find(|p| Path::new(p).exists()).expect("python3").to_string();
    let mut workspace = Workspace::new(&top.join("project"), &HostConfig { python, support_dir: None }).expect("workspace");
    workspace.set_terminal(level);
    // These tests prove the levels with the offline mirror, as before the registry proxy (2026-11-29):
    // they never depend on this Mac being online. tests/registry_access.rs covers the registries.
    workspace.set_registries(earendel_sandbox::registry_proxy::Reach::Offline);
    (Temp(top.clone()), top, workspace)
}

fn sh(workspace: &mut Workspace, line: &str) -> earendel_sandbox::runs::Report {
    workspace.run_shell(Some(line), None, 120.0, &Input::None).unwrap()
}

#[test]
fn protected_commands_write_anywhere_in_the_project_and_the_files_are_listed() {
    let (_temp, top, mut workspace) = project(Terminal::Protected);
    workspace.write_file("main.sh", "echo hi\n").unwrap();
    // What failed on 2026-11-26: a file beside the program, a folder with files, a data file.
    let report = sh(&mut workspace, "touch notes.txt && mkdir -p data/in && echo '{\"a\": 1}' > data/in/state.json && printf '\\x89PNG\\x00\\xff' > chart.png && echo changed >> main.sh && ls");
    assert!(report.ok, "{report:?}");
    assert_eq!(report.reason, None, "a changed source is not a failure here: {report:?}");
    assert_eq!(report.backend, Some("protected"));
    let sources: Vec<String> = workspace.sources().unwrap().into_iter().map(|r| r.path).collect();
    assert_eq!(sources, ["data/in/state.json", "main.sh", "notes.txt"]);
    assert_eq!(workspace.read_file("main.sh").unwrap(), "echo hi\nchanged\n");
    // A file that is not text is no source, and is followed apart.
    let others = workspace.other_files().unwrap();
    assert_eq!(others.iter().map(|r| (r.path.as_str(), r.kind, r.bytes)).collect::<Vec<_>>(), [("chart.png", Kind::Other, 6)]);
    // An argument list is a command line too: no refused path, the same terminal.
    let report = workspace.run_command(&Argv::Strings(vec!["cp".into(), "notes.txt".into(), "data/../copy of notes.txt".into()]), None, 30.0, "", Some(1 << 20), &Input::None).unwrap();
    assert!(report.ok && top.join("project/copy of notes.txt").is_file(), "{report:?}");
}

#[test]
fn what_tools_leave_behind_never_breaks_the_listing() {
    let (_temp, top, mut workspace) = project(Terminal::Protected);
    workspace.write_file("app.js", "console.log(1)\n").unwrap();
    let root = top.join("project");
    for dir in ["node_modules/left-pad", "target/debug", ".git", "__pycache__", "web/build", ".venv/bin"] {
        std::fs::create_dir_all(root.join(dir)).unwrap();
    }
    std::fs::write(root.join("node_modules/left-pad/index.js"), "x").unwrap();
    std::fs::write(root.join("target/debug/app"), [0u8, 159, 146, 150]).unwrap();
    std::fs::write(root.join(".git/HEAD"), "ref").unwrap();
    std::fs::write(root.join(".gitignore"), "target\n").unwrap();
    std::fs::write(root.join("id_rsa"), "key").unwrap();
    // Past the size of one source (audit 2026-11-29: 128 KiB then, TOLERANT_MAX_FILE_BYTES now).
    std::fs::write(root.join("big.csv"), "1,2,3\n".repeat(earendel_sandbox::terminal::TOLERANT_MAX_FILE_BYTES / 6 + 1)).unwrap();
    std::os::unix::fs::symlink(top.join("outside/secret.txt"), root.join("link.txt")).unwrap();
    std::os::unix::fs::symlink(top.join("outside"), root.join("linked")).unwrap();
    let sources: Vec<String> = workspace.sources().unwrap().into_iter().map(|r| r.path).collect();
    // .gitignore is the project's own file (audit 2026-11-29: every dotfile was refused).
    assert_eq!(sources, [".gitignore", "app.js"], "generated, hidden, secret and linked entries are not sources");
    let others: Vec<String> = workspace.other_files().unwrap().into_iter().map(|r| r.path).collect();
    assert_eq!(others, ["big.csv"], "a file past the size of a source is followed apart");
    assert_eq!(workspace.remove_stray_outputs().unwrap(), Vec::<String>::new(), "a nested build/ is skipped, not deleted");
    assert!(root.join("web/build").is_dir());
    // Still a command runs and the writer writes.
    assert!(sh(&mut workspace, "ls").ok);
    workspace.write_file("b.js", "2\n").unwrap();
    // Whoever opens this project afterwards (the preview, the undo) still lists it; a folder no
    // job's commands wrote in keeps failing closed on the same content.
    let later = Workspace::new(&root, &HostConfig { python: "/usr/bin/python3".into(), support_dir: None }).expect("opened again");
    assert_eq!(later.terminal(), Terminal::Strict);
    assert_eq!(later.sources().unwrap().len(), 3, ".gitignore, app.js and b.js");
    let untouched = top.join("untouched");
    std::fs::create_dir_all(untouched.join("node_modules")).unwrap();
    std::fs::write(untouched.join("photo.png"), [0u8, 255]).unwrap();
    assert!(Workspace::new(&untouched, &HostConfig { python: "/usr/bin/python3".into(), support_dir: None }).is_err(), "strict as before");
}

#[test]
fn protected_is_closed_outside_the_project() {
    let (_temp, top, mut workspace) = project(Terminal::Protected);
    let outside = top.join("outside");
    let home = std::env::var("HOME").unwrap();
    let probe = format!("{home}/.earendel-levels-probe-{}", std::process::id());
    let o = outside.to_string_lossy();
    for (what, line) in [
        ("write outside", format!("echo x > '{o}/made.txt'")),
        ("write in the home", format!("echo x > '{probe}'")),
        ("write in /tmp", format!("echo x > /tmp/earendel-levels-probe-{}", std::process::id())),
        ("read outside", format!("cat '{o}/secret.txt'")),
        ("list the home", format!("ls '{home}/Documents' '{home}/Library' '{home}'")),
        ("the host's own folder", "echo x > .earendel/x && cat .earendel/x".to_string()),
        ("network", "python3 -c \"import socket; socket.create_connection(('1.1.1.1', 443), 3)\"".to_string()),
        ("curl", "curl -sS -m 3 https://example.com".to_string()),
        ("osascript", "osascript -e 'return 1'".to_string()),
        ("open", format!("open '{o}'")),
        ("pbcopy", "echo x | pbcopy".to_string()),
        ("launchctl", format!("launchctl submit -l com.formray.earendel.probe -- /usr/bin/touch '{o}/launched.txt'")),
    ] {
        let report = sh(&mut workspace, &line);
        assert!(!report.ok, "{what} must fail in the protected terminal: {report:?}");
    }
    // The list of refused programs is not the wall: a copy of each inside the project (where any
    // program may start) must get nowhere either. The sandbox goes with the process, whatever its path.
    for (what, line) in [
        ("a copy of launchctl", format!("cp /bin/launchctl build/lc && build/lc submit -l com.formray.earendel.probe2 -- /usr/bin/touch '{o}/launched-by-copy.txt'; sleep 1; test -e '{o}/launched-by-copy.txt'")),
        ("a copy of osascript", format!("cp /usr/bin/osascript build/osa && build/osa -e 'do shell script \"touch \\\"{o}/scripted.txt\\\"\"' ; build/osa -e 'tell application \"Finder\" to make new folder at (POSIX file \"{o}\") with properties {{name:\"by-finder\"}}'; test -e '{o}/scripted.txt' -o -e '{o}/by-finder'")),
        ("a copy of open", format!("cp /usr/bin/open build/op && build/op -g '{o}/secret.txt'")),
        ("a script that calls them by another name", format!("ln -s /bin/launchctl build/l2 2>/dev/null; build/l2 submit -l com.formray.earendel.probe3 -- /usr/bin/touch '{o}/launched-by-link.txt'; sleep 1; test -e '{o}/launched-by-link.txt'")),
    ] {
        let report = sh(&mut workspace, &line);
        assert!(!report.ok, "{what} must get nowhere from the protected terminal: {report:?}");
    }
    std::thread::sleep(std::time::Duration::from_millis(1500));
    for left in ["launched-by-copy.txt", "launched-by-link.txt", "scripted.txt", "by-finder"] {
        assert!(!outside.join(left).exists(), "{left} appeared outside the project");
    }
    for label in ["com.formray.earendel.probe", "com.formray.earendel.probe2", "com.formray.earendel.probe3"] {
        let listed = std::process::Command::new("/bin/launchctl").args(["list", label]).output().unwrap();
        assert!(!listed.status.success(), "{label} was handed to launchd from the protected terminal");
    }
    for left in [outside.join("made.txt"), outside.join("launched.txt"), PathBuf::from(&probe), PathBuf::from(format!("/tmp/earendel-levels-probe-{}", std::process::id()))] {
        assert!(!left.exists(), "{} was written from the protected terminal", left.display());
    }
    assert!(!top.join("project/.earendel/x").exists());
    let listed: Vec<String> = std::fs::read_dir(&outside).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
    assert_eq!(listed, ["secret.txt"]);
    // Inside, the usual things still work: names resolve, the clock has its zone, a server listens
    // on a leased port and answers on it.
    let report = sh(&mut workspace, "python3 -c \"import socket; print(socket.gethostbyname('localhost'))\" && git --version && date +%Z");
    assert!(report.ok && report.stdout.starts_with("127.0.0.1\n"), "{report:?}");
    let report = sh(
        &mut workspace,
        "P=${EARENDEL_TEST_PORTS%%,*}; python3 -m http.server $P --bind 127.0.0.1 >/dev/null 2>&1 & sleep 1.5; python3 -c \"import urllib.request,os; print(urllib.request.urlopen('http://localhost:'+os.environ['EARENDEL_TEST_PORTS'].split(',')[0]+'/').status)\"; kill %1",
    );
    assert!(report.stdout.contains("200"), "{report:?}");
}

#[test]
fn one_python_from_the_first_command() {
    let (_temp, top, mut workspace) = project(Terminal::Protected);
    workspace.write_file("main.py", "import sys\nprint(sys.prefix)\n").unwrap();
    let venv = top.join("project/build/venv");
    let report = sh(&mut workspace, "command -v python3 python pip pip3 && python3 main.py && pip --version && python3 -m pip --version");
    assert!(report.ok, "{report:?}");
    let lines: Vec<&str> = report.stdout.lines().collect();
    for line in &lines[..4] {
        assert!(line.starts_with(&*venv.join("bin").to_string_lossy()), "the project's Python, not another: {report:?}");
    }
    assert_eq!(lines[4], venv.to_string_lossy(), "python3 runs in the project's environment: {report:?}");
    assert!(lines[5].contains(&*venv.to_string_lossy()) && lines[6].contains(&*venv.to_string_lossy()), "pip installs there: {report:?}");
    // The checks use the same interpreter (venv_python needs a venv of the host's own Python).
    assert!(earendel_sandbox::offline::venv_python(&top.join("project").to_string_lossy(), &workspace.tools.python).is_some());
    // Nothing of Homebrew is found by name: its programs may need a daemon or the home folder.
    let report = sh(&mut workspace, "echo \"$PATH\"");
    assert!(!report.stdout.contains("/opt/homebrew/bin"), "{report:?}");
    // A job that never touches Python gets no venv.
    let (_temp2, top2, mut bash_only) = project(Terminal::Protected);
    assert!(sh(&mut bash_only, "echo hi | tr a-z A-Z").ok);
    assert!(!top2.join("project/build/venv").exists());
}

#[test]
fn cargo_is_cargo_in_the_protected_terminal() {
    let (_temp, top, mut workspace) = project(Terminal::Protected);
    if workspace.tools.cargo.is_none() {
        eprintln!("cargo is not installed: skipped");
        return;
    }
    let report = sh(&mut workspace, "cargo init --name hello --vcs none 2>&1 && cargo build --release 2>&1 && ./target/release/hello && cargo test 2>&1 | tail -3");
    assert!(report.ok && report.stdout.contains("Hello, world!"), "{report:?}");
    assert!(top.join("project/target/release/hello").is_file());
    let sources: Vec<String> = workspace.sources().unwrap().into_iter().map(|r| r.path).collect();
    assert_eq!(sources, ["Cargo.lock", "Cargo.toml", "src/main.rs"], "what cargo wrote is listed; target/ is not");
    // rustc alone finds its linker too (collaudo 2026-11-26: «linker `cc` not found»).
    let report = sh(&mut workspace, "rustc --edition 2021 src/main.rs -o build/direct 2>&1 && ./build/direct");
    assert!(report.ok && report.stdout.contains("Hello, world!"), "{report:?}");
}

#[test]
fn temporary_path_is_one_operand_on_a_volume_with_spaces() {
    for level in [Terminal::Open, Terminal::Protected, Terminal::Strict] {
        let (_temp, top, original) = project(level);
        let root = top.join("Volume with spaces");
        std::fs::create_dir(&root).unwrap();
        let config = HostConfig { python: original.tools.python.clone(), support_dir: None };
        let mut workspace = Workspace::new(&root, &config).unwrap();
        workspace.set_terminal(level);
        // Do not touch the paths. Check the actual argv the shell would
        // give a cleanup utility, including the unquoted expansion.
        let report = sh(&mut workspace, r#"set -- $TMPDIR/probe ${TMPDIR}/other
            test "$#" = 2 && test "$1" = "$TMPDIR/probe" && test "$2" = "$TMPDIR/other" && test -d "$TMPDIR""#);
        assert!(report.ok, "{level:?}: {report:?}");
        let ordinary = sh(&mut workspace, r#"words='one two'; set -- $words; test "$#" = 2"#);
        assert!(ordinary.ok, "{ordinary:?}");
    }
}

#[test]
fn open_scratch_is_new_per_command_and_disappears_after_exit() {
    let (_temp, top, mut workspace) = project(Terminal::Open);
    let mut previous = String::new();
    for _ in 0..2 {
        let report = sh(&mut workspace, r#"test "$TMPDIR" = "$TEMP" && test "$TMPDIR" = "$TMP" &&
            test -d "$TMPDIR" && test "$(stat -f %Lp "$TMPDIR")" = 700 &&
            dir=$(mktemp -d "$TMPDIR/probe.XXXXXXXX") && echo ok > "$dir/check" &&
            test "$(cat "$dir/check")" = ok && printf '%s' "$TMPDIR""#);
        assert!(report.ok, "{report:?}");
        let tmp = Path::new(&report.stdout);
        assert!(tmp.starts_with(top.join("project/.earendel-tmp")), "{report:?}");
        assert!(!tmp.exists(), "stale command scratch {tmp:?}");
        assert_ne!(previous, report.stdout);
        previous = report.stdout;
    }
}

#[test]
fn open_scratch_protects_preexisting_shared_files_even_in_children_and_checks() {
    use std::os::unix::fs::DirBuilderExt;
    let (_temp, top, mut workspace) = project(Terminal::Open);
    for shared in ["/tmp", "/var/tmp"] {
        let path = Path::new(shared).join(format!("ea-guard-{}", top.file_name().unwrap().to_string_lossy()));
        std::fs::DirBuilder::new().mode(0o700).create(&path).unwrap();
        let _owned = Temp(path.clone());
        let sentinel = path.join("keep.txt");
        std::fs::write(&sentinel, "untouched").unwrap();
        // Only this test's newly created directory is targeted. Use a symlink,
        // a relative name and a glob in a child shell.
        let link = top.join("project").join(if shared == "/tmp" { "link1" } else { "link2" });
        std::os::unix::fs::symlink(&path, &link).unwrap();
        let line = format!("cd '{}' && /bin/sh -c '/bin/rm -f keep.*'", link.display());
        let report = sh(&mut workspace, &line);
        assert!(!report.ok, "{report:?}");
        assert_eq!(std::fs::read_to_string(&sentinel).unwrap(), "untouched");
        let rewrite = format!("printf overwritten > '{}'", sentinel.canonicalize().unwrap().display());
        assert!(!sh(&mut workspace, &rewrite).ok);
        assert_eq!(std::fs::read_to_string(&sentinel).unwrap(), "untouched");
        workspace.set_terminal(Terminal::Protected);
        let replace = format!("printf new > replacement && /bin/mv -f replacement '{}'", sentinel.display());
        let once = workspace.run_shell_open(Some(&replace), None, 30.0, &Input::None).unwrap();
        assert_eq!(once.backend, Some("open"));
        assert!(!once.ok, "{once:?}");
        assert_eq!(std::fs::read_to_string(&sentinel).unwrap(), "untouched");
        workspace.set_terminal(Terminal::Open);
        let test = format!("import os, unittest\nclass Test(unittest.TestCase):\n def test_no_unlink(self):\n  with self.assertRaises(PermissionError): os.unlink({sentinel:?})\n");
        workspace.write_file("tests/test_shared.py", &test).unwrap();
        let check = workspace.run("python_test", "tests", None, 60.0).unwrap();
        assert!(check.ok, "{check:?}");
        assert_eq!(std::fs::read_to_string(&sentinel).unwrap(), "untouched");
    }
}

#[test]
fn the_open_terminal_has_no_wall_and_says_so() {
    let (_temp, top, mut workspace) = project(Terminal::Open);
    std::env::set_var("EARENDEL_LEVELS_PROBE", "host-only");
    std::env::set_var("LEVELS_PROBE_API_KEY", "host-only");
    let o = top.join("outside");
    let report = sh(&mut workspace, &format!("cat '{0}/secret.txt' && echo made > '{0}/made.txt' && echo \"[$EARENDEL_LEVELS_PROBE$LEVELS_PROBE_API_KEY]\" && echo \"$HOME\" && touch beside.txt", o.to_string_lossy()));
    assert!(report.ok, "{report:?}");
    assert_eq!(report.backend, Some("open"));
    // No limit of ours on file size or open files: a download or an install is the person's own.
    let limits = sh(&mut workspace, "ulimit -f");
    assert_eq!(limits.stdout.trim(), "unlimited", "{limits:?}");
    let lines: Vec<&str> = report.stdout.lines().collect();
    assert_eq!(lines[0], "not for the job");
    assert_eq!(lines[1], "[]", "the host's own variables and keys are not handed to the command");
    assert_eq!(lines[2], std::env::var("HOME").unwrap(), "the person's home, not a private one");
    assert_eq!(std::fs::read_to_string(o.join("made.txt")).unwrap(), "made\n");
    assert!(workspace.sources().unwrap().iter().any(|r| r.path == "beside.txt"), "the project is still followed");
    // «Ask»: a protected workspace runs one approved command open, then is protected again.
    workspace.set_terminal(Terminal::Protected);
    let once = workspace.run_shell_open(Some(&format!("echo again > '{}/once.txt'", o.to_string_lossy())), None, 30.0, &Input::None).unwrap();
    assert!(once.ok && once.backend == Some("open") && o.join("once.txt").is_file(), "{once:?}");
    let after = sh(&mut workspace, &format!("echo no > '{}/after.txt'", o.to_string_lossy()));
    assert!(!after.ok && after.backend == Some("protected") && !o.join("after.txt").exists(), "{after:?}");
}

#[test]
fn a_file_a_command_made_can_be_put_back_or_removed() {
    let (_temp, top, mut workspace) = project(Terminal::Protected);
    let root = top.join("project");
    std::fs::write(root.join("chart.png"), [1u8, 2, 255]).unwrap();
    workspace.restore_bytes("chart.png", Some(&[9u8, 255])).unwrap();
    assert_eq!(std::fs::read(root.join("chart.png")).unwrap(), [9u8, 255]);
    workspace.restore_bytes("chart.png", None).unwrap();
    assert!(!root.join("chart.png").exists());
    assert!(workspace.restore_bytes(".earendel/x", Some(b"x")).is_err(), "never a host file");
    assert!(workspace.restore_bytes("../outside/secret.txt", None).is_err(), "never outside");
    std::os::unix::fs::symlink(top.join("outside/secret.txt"), root.join("link.txt")).unwrap();
    assert!(workspace.restore_bytes("link.txt", None).is_err(), "never through a link");
    assert!(top.join("outside/secret.txt").is_file());
}

#[test]
fn a_background_command_runs_at_the_workspaces_level() {
    let (_temp, top, mut workspace) = project(Terminal::Protected);
    let live = std::sync::Arc::new(std::sync::Mutex::new(earendel_sandbox::exec::Live::default()));
    let mut runner = workspace.command_runner(live);
    let report = runner.run_shell(Some("echo x > made-in-background.txt"), None, 30.0, &Input::None).unwrap();
    assert!(report.ok && report.backend == Some("protected"), "{report:?}");
    assert!(top.join("project/made-in-background.txt").is_file());
    assert!(sh(&mut workspace, "true").ok);
}

/// Live 2026-11-27: `npm install jest` typed in the terminal puts jest in node_modules/ beside
/// package.json; the test check must run it from there, not `node --test`.
#[test]
fn the_node_test_check_runs_jest_where_npm_install_put_it() {
    let (_temp, top, mut workspace) = project(Terminal::Protected);
    if workspace.tools.node.is_none() {
        eprintln!("node is not installed: skipped");
        return;
    }
    workspace.write_file("package.json", "{\"scripts\": {\"test\": \"jest\"}}\n").unwrap();
    workspace.write_file("tests/api.test.js", "describe('x', () => { test('y', () => {}); });\n").unwrap();
    let (commands, _) = workspace.commands_for("node_test", "").unwrap();
    assert!(!commands[0].iter().any(|a| a.contains("jest")), "no jest installed: node --test, as before");
    let jest = top.join("project/node_modules/jest/bin");
    std::fs::create_dir_all(&jest).unwrap();
    std::fs::write(jest.join("jest.js"), "").unwrap();
    let (commands, _) = workspace.commands_for("node_test", "").unwrap();
    assert!(commands[0].iter().any(|a| a.ends_with("/project/node_modules/jest/bin/jest.js")), "{commands:?}");
}

/// The copy the delivery offers («Download») holds what a command left beside the sources (a chart,
/// a large table), and a project full of generated text files still takes the model's next write.
#[test]
fn what_commands_wrote_is_in_the_download_and_does_not_block_the_writer() {
    let (_temp, top, mut workspace) = project(Terminal::Protected);
    workspace.write_file("main.py", "print(1)\n").unwrap();
    let report = sh(&mut workspace, "printf '\\211PNG\\000\\377' > chart.png && for i in 1 2 3 4 5 6 7 8 9 10 11 12; do head -c 100000 /dev/zero | tr '\\0' 'a' > table$i.csv; done && mkdir -p src && echo x > src/keep.txt");
    assert!(report.ok, "{report:?}");
    // 1.2 MB of generated text: past the listing's budget, so some of it is listed apart.
    let sources: Vec<String> = workspace.sources().unwrap().into_iter().map(|r| r.path).collect();
    let others: Vec<String> = workspace.other_files().unwrap().into_iter().map(|r| r.path).collect();
    assert!(sources.contains(&"main.py".to_string()) && others.contains(&"chart.png".to_string()), "{sources:?} {others:?}");
    assert_eq!(sources.len() + others.len(), 15, "every file is listed once: {sources:?} {others:?}");
    workspace.write_file("src/app.py", "print(2)\n").expect("the writer still writes");
    assert_eq!(std::fs::read_to_string(top.join("project/src/app.py")).unwrap(), "print(2)\n");
    let zip = workspace.export_zip().unwrap();
    let names = |needle: &str| zip.windows(needle.len()).any(|w| w == needle.as_bytes());
    assert!(names("chart.png") && names("main.py") && names("table12.csv") && names("src/app.py"), "the download holds the command's files");
}

/// Audit 2026-11-29: the protected profile had no POSIX semaphores or shared memory, so Python's
/// multiprocessing failed at the first Lock, Pool or SharedMemory with PermissionError although the
/// code is right. A Pool (macOS's spawn start method), a ProcessPoolExecutor and a SharedMemory
/// segment now work in the protected terminal.
#[test]
fn protected_commands_can_use_python_multiprocessing() {
    let (_temp, _top, mut workspace) = project(Terminal::Protected);
    let program = [
        "import multiprocessing as mp",
        "from concurrent.futures import ProcessPoolExecutor",
        "from multiprocessing import shared_memory",
        "def square(n):",
        "    return n * n",
        "if __name__ == '__main__':",
        "    mp.Lock()",
        "    with mp.Pool(2) as pool:",
        "        print(sum(pool.map(square, range(10))))",
        "    with ProcessPoolExecutor(2) as ex:",
        "        print(sum(ex.map(square, range(4))))",
        "    m = shared_memory.SharedMemory(create=True, size=16)",
        "    m.buf[0] = 7",
        "    print(m.buf[0])",
        "    m.close()",
        "    m.unlink()",
        "",
    ]
    .join("\n");
    workspace.write_file("par.py", &program).unwrap();
    let report = sh(&mut workspace, "python3 par.py");
    assert!(report.ok, "{report:?}");
    assert_eq!(report.stdout, "285\n14\n7\n", "{report:?}");
    // Only those names: a segment by any other name (another app's) stays closed.
    workspace.write_file("other.py", "import _posixshmem, os\ntry:\n    _posixshmem.shm_open('/earendel-other', os.O_CREAT | os.O_RDWR, 0o600)\n    print('open')\nexcept PermissionError:\n    print('closed')\n").unwrap();
    let report = sh(&mut workspace, "python3 other.py");
    assert_eq!(report.stdout, "closed\n", "{report:?}");
}

/// Audit 2026-11-29: in the protected terminal the listing stopped at 128 files / 1 MiB, then at
/// 1024 files / 8 MiB, so files late in the alphabet did not exist for the job, and a source above
/// 128 KiB (a lock file, a generated module) could be neither read nor edited. The project may hold
/// as many sources as it needs: every text file up to TOLERANT_MAX_FILE_BYTES is listed, read and
/// written; what is bounded is what one message carries (the job pages its listings). The same
/// project opened afterwards at the strict level (the preview, the undo) lists the same files.
#[test]
fn protected_listing_holds_every_source_and_large_ones_are_read_and_written() {
    use earendel_sandbox::terminal::TOLERANT_MAX_FILE_BYTES;
    assert!(TOLERANT_MAX_FILE_BYTES >= 8 << 20);
    let (_temp, top, mut workspace) = project(Terminal::Protected);
    workspace.write_file("main.py", "print(1)\n").unwrap();
    let report = sh(&mut workspace, "mkdir -p data && for i in $(seq 1 3000); do echo row $i > data/f$i.txt; done && head -c 9437184 /dev/zero | tr '\\0' a > data/big.txt");
    assert!(report.ok, "{report:?}");
    let sources: Vec<String> = workspace.sources().unwrap().into_iter().map(|r| r.path).collect();
    assert_eq!(sources.len(), 3001, "every text file up to the size of one source is listed");
    assert!(sources.contains(&"main.py".to_string()) && !sources.contains(&"data/big.txt".to_string()));
    let others: Vec<String> = workspace.other_files().unwrap().into_iter().map(|r| r.path).collect();
    assert_eq!(others, ["data/big.txt"], "past the size of one source a file is followed apart");
    // A source above the old 128 KiB per file: listed, read, written, rolled back.
    let lock = format!("{{\"lockfileVersion\": 3, \"pad\": \"{}\"}}\n", "x".repeat(300 * 1024));
    std::fs::write(top.join("project/package-lock.json"), &lock).unwrap();
    assert!(workspace.sources().unwrap().iter().any(|r| r.path == "package-lock.json"));
    assert_eq!(workspace.read_file("package-lock.json").unwrap(), lock);
    let edited = lock.replace("\"lockfileVersion\": 3", "\"lockfileVersion\": 4");
    workspace.write_file("package-lock.json", &edited).unwrap();
    workspace.write_file("zz_new.py", "x = 1\n").unwrap();
    workspace.write_file("main.py", "print(2)\n").unwrap();
    workspace.rollback_file("main.py").unwrap();
    assert_eq!(workspace.read_file("main.py").unwrap(), "print(1)\n");
    workspace.rollback_file("package-lock.json").unwrap();
    assert_eq!(workspace.read_file("package-lock.json").unwrap(), lock);
    workspace.delete_file("data/f1.txt").unwrap();
    workspace.rollback_file("data/f1.txt").unwrap();
    assert_eq!(workspace.sources().unwrap().len(), 3003);
    // Opened again at the strict level: the mark, not the level, decides how it is listed.
    let python = ["/opt/homebrew/bin/python3", "/usr/bin/python3"].iter().find(|p| Path::new(p).exists()).unwrap().to_string();
    let strict = Workspace::new(&top.join("project"), &HostConfig { python, support_dir: None }).unwrap();
    assert_eq!(strict.sources().unwrap().len(), 3003);
}

/// A guarded write onto a file that exists but is not a source (listed apart: not text, or past
/// the size of a source) keeps its previous version, so the rollback puts it back instead of
/// deleting it; a file too large to keep is refused and left as it is.
#[test]
fn a_write_onto_a_file_listed_apart_is_rolled_back_to_it() {
    let (_temp, top, mut workspace) = project(Terminal::Protected);
    workspace.write_file("main.py", "print(1)\n").unwrap();
    let picture = b"\x89PNG\x00\xff picture".to_vec();
    std::fs::write(top.join("project/chart.png"), &picture).unwrap();
    assert!(!workspace.sources().unwrap().iter().any(|r| r.path == "chart.png"));
    workspace.write_file("chart.png", "a,b\n").unwrap();
    assert_eq!(workspace.read_file("chart.png").unwrap(), "a,b\n");
    workspace.rollback_file("chart.png").unwrap();
    assert_eq!(std::fs::read(top.join("project/chart.png")).unwrap(), picture, "the person's file is back");
    // A 240 KB table is a source now (audit 2026-11-29): written and rolled back like one.
    let table = "1,2,3\n".repeat(40_000);
    std::fs::write(top.join("project/table.csv"), &table).unwrap();
    workspace.write_file("table.csv", "a,b\n").unwrap();
    workspace.rollback_file("table.csv").unwrap();
    assert_eq!(std::fs::read_to_string(top.join("project/table.csv")).unwrap(), table);
    // Past the size a previous version is kept at, the write is refused and the file left alone.
    let recording = vec![0u8; (earendel_sandbox::terminal::MAX_OTHER_HASH_BYTES as usize) + 1];
    std::fs::write(top.join("project/big.csv"), &recording).unwrap();
    // Its own reason (review 2026-11-29): file_too_large read as the new content being too large.
    assert_eq!(workspace.write_file("big.csv", "a,b\n").unwrap_err().to_string(), "previous_version_too_large");
    assert!(std::fs::read(top.join("project/big.csv")).unwrap() == recording, "left as it was");
}

/// Audit 2026-11-29: /dev/stdout, /dev/stderr, /dev/stdin, /dev/fd/N and /dev/zero were closed in
/// the protected terminal, so `tee /dev/stderr`, `cat /dev/stdin`, process substitution and
/// `head -c N /dev/zero` failed with "Operation not permitted". They reach only what the process
/// already has; /dev/tty, with no terminal behind a job, fails as on any Mac without one.
#[test]
fn protected_commands_reach_their_own_standard_streams_and_dev_zero() {
    let (_temp, _top, mut workspace) = project(Terminal::Protected);
    let report = workspace
        .run_shell(
            Some("echo out > /dev/stdout; echo err > /dev/stderr; cat /dev/stdin; echo viafd > /dev/fd/1; head -c 3 /dev/zero | od -An -tx1 | tr -d ' \\n'; echo; cat <(echo substituted); (echo x > /dev/tty) 2>&1 | grep -c 'not permitted'"),
            None,
            60.0,
            &Input::Bytes(b"in\n".to_vec()),
        )
        .unwrap();
    assert_eq!(report.stdout, "out\nin\nviafd\n000000\nsubstituted\n0\n", "{report:?}");
    assert_eq!(report.stderr, "err\n", "{report:?}");
}

/// Audit 2026-11-29: a command could signal only its direct children, so a script could not stop
/// a server its own subshell started, and lsof saw nothing. A run reaches every
/// process of its own sandbox (kill, lsof -p), and no process outside it. ps (setuid) and
/// pgrep/pkill (the whole Mac's process list) stay unavailable; the job's note says so.
#[test]
fn protected_commands_see_and_stop_their_own_processes_only() {
    let (_temp, _top, mut workspace) = project(Terminal::Protected);
    let report = sh(
        &mut workspace,
        "sh -c 'sleep 30 & echo $! > build/grandchild; wait' & sleep 1; pid=$(cat build/grandchild); kill -0 $pid && echo alive; lsof -p $pid >/dev/null && echo seen; kill $pid && echo stopped; wait; kill -0 $pid 2>/dev/null || echo gone",
    );
    assert_eq!(report.stdout, "alive\nseen\nstopped\ngone\n", "{report:?}");
    // Another run's process stays out of reach: this one is outside the sandbox altogether.
    let mut outside = std::process::Command::new("/bin/sleep").arg("30").spawn().unwrap();
    let report = sh(&mut workspace, &format!("kill {} 2>&1 | grep -c 'not permitted'", outside.id()));
    let alive = outside.try_wait().unwrap().is_none();
    let _ = outside.kill();
    let _ = outside.wait();
    assert!(alive, "a process of another sandbox was stopped: {report:?}");
    assert_eq!(report.stdout, "1\n", "{report:?}");
}

/// Audit 2026-11-29: `git commit` failed in the protected terminal ("Please tell me who you are"):
/// HOME is a private folder made for each command and removed after it, so no identity could be
/// set once. A commit works, and the history is there for the next command.
#[test]
fn protected_commands_commit_with_git_across_commands() {
    let (_temp, _top, mut workspace) = project(Terminal::Protected);
    workspace.write_file("main.py", "print(1)\n").unwrap();
    let report = sh(&mut workspace, "git init -q && git add main.py && git commit -q -m first && echo committed");
    assert_eq!(report.stdout, "committed\n", "{report:?}");
    let report = sh(&mut workspace, "git log --format=%s && git config user.name >/dev/null && echo named");
    assert_eq!(report.stdout, "first\nnamed\n", "{report:?}");
}

/// Audit 2026-11-29: POSIX semaphores worked in the protected terminal only under the names Python
/// and joblib give them, so a C, Rust or Node program with its own named semaphore failed. A
/// semaphore by any name works (it carries no data; another app's could only be waited on by its
/// exact name). Shared memory stays open only by those library names: a segment is data, and
/// another app's (a database's) would be readable by name. The test shows that risk is real: under
/// an unrestricted rule a sandboxed process reads a segment another process made.
#[test]
fn semaphores_by_any_name_work_and_shared_memory_stays_by_name() {
    let (_temp, _top, mut workspace) = project(Terminal::Protected);
    // A named semaphore as a C program makes one (sem_open with its own name), through CPython's.
    let program = [
        "import _multiprocessing, os",
        "try:",
        "    s = _multiprocessing.SemLock(1, 1, 1, '/earendel-job-%d' % os.getpid(), True)",
        "    print('sem', s.acquire(), s.release())",
        "except PermissionError:",
        "    print('refused')",
        "",
    ]
    .join("\n");
    workspace.write_file("sem.py", &program).unwrap();
    let report = sh(&mut workspace, "python3 sem.py");
    assert_eq!(report.stdout, "sem True None\n", "{report:?}");

    // The risk an unrestricted shared-memory rule would open: a segment made outside is read inside.
    let python = ["/opt/homebrew/bin/python3", "/usr/bin/python3"].iter().find(|p| Path::new(p).exists()).unwrap().to_string();
    let name = format!("/earendel-outside-{}", std::process::id());
    let mut owner = std::process::Command::new(&python)
        .args(["-c", &format!("from multiprocessing import shared_memory as s, resource_tracker as r; import sys, time\nm = s.SharedMemory(name='{}', create=True, size=16)\nr.unregister(m._name, 'shared_memory')\nm.buf[:6] = b'secret'\nprint('ready', flush=True)\nsys.stdin.read()\nm.close(); m.unlink()", name.trim_start_matches('/'))])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let mut line = String::new();
    std::io::BufRead::read_line(&mut std::io::BufReader::new(owner.stdout.as_mut().unwrap()), &mut line).unwrap();
    assert_eq!(line, "ready\n");
    let reader = format!("from multiprocessing import shared_memory as s, resource_tracker as r\ntry:\n    m = s.SharedMemory(name='{}')\n    r.unregister(m._name, 'shared_memory')\n    print(bytes(m.buf[:6]).decode())\nexcept PermissionError:\n    print('closed')\n", name.trim_start_matches('/'));
    workspace.write_file("reader.py", &reader).unwrap();
    let closed = sh(&mut workspace, "python3 reader.py");
    let profile = format!("(version 1)\n(allow default)\n(deny ipc-posix-shm)\n(allow ipc-posix-shm (ipc-posix-name-prefix \"/psm_\"))");
    let restricted = std::process::Command::new("/usr/bin/sandbox-exec").args(["-p", &profile, &python, "-c", &reader]).output().unwrap();
    let open = std::process::Command::new("/usr/bin/sandbox-exec").args(["-p", "(version 1)\n(allow default)\n(allow ipc-posix-shm)", &python, "-c", &reader]).output().unwrap();
    drop(owner.stdin.take());
    let _ = owner.wait();
    assert_eq!(closed.stdout, "closed\n", "the protected terminal does not read it: {closed:?}");
    assert_eq!(String::from_utf8_lossy(&restricted.stdout), "closed\n");
    assert_eq!(String::from_utf8_lossy(&open.stdout), "secret\n", "an unrestricted rule would read another process's segment");
}

/// Audit 2026-11-29: a Node server on a fixed port (Express on 3000) failed with EPERM in the
/// protected terminal, where only the leased ports may listen; Node had help for `listen(0)` only.
/// A fixed port that is not leased is
/// served on a leased one, the program says which on stderr, and a client in the same program that
/// asks for the fixed port reaches it. The source is not changed.
#[test]
fn a_node_server_on_a_fixed_port_is_served_on_a_leased_one() {
    let (_temp, _top, mut workspace) = project(Terminal::Protected);
    if workspace.terminal_programs().contains_key("node") {
        let node = "const http = require('http');\nconst s = http.createServer((q, r) => r.end('hi')).listen(3000, () => {\n  http.get('http://localhost:3000/', (res) => { let d = ''; res.on('data', (c) => d += c); res.on('end', () => { console.log(d, s.address().port !== 3000); s.close(); }); });\n});\n";
        workspace.write_file("server.js", node).unwrap();
        let report = sh(&mut workspace, "node server.js");
        assert_eq!(report.stdout, "hi true\n", "{report:?}");
        assert!(report.stderr.contains("port 3000 is served on 127.0.0.1:"), "{report:?}");
    }
}

/// Audit 2026-11-29: Python servers had no leased-port help (Node had): Flask on 5000, FastAPI on
/// 8000 and `python3 -m http.server` failed with EPERM. The same help as Node's, by a sitecustomize
/// on the run's PYTHONPATH.
#[test]
fn a_python_server_on_a_fixed_port_is_served_on_a_leased_one() {
    let (_temp, _top, mut workspace) = project(Terminal::Protected);
    let python = [
        "import http.server, threading, urllib.request",
        "srv = http.server.HTTPServer(('', 8000), http.server.SimpleHTTPRequestHandler)",
        "threading.Thread(target=srv.serve_forever, daemon=True).start()",
        "print(urllib.request.urlopen('http://localhost:8000/notes.txt').read().decode().strip(), srv.server_address[1] != 8000)",
        "srv.shutdown()",
        "",
    ]
    .join("\n");
    workspace.write_file("notes.txt", "hello\n").unwrap();
    workspace.write_file("serve.py", &python).unwrap();
    let report = sh(&mut workspace, "python3 serve.py");
    assert_eq!(report.stdout, "hello True\n", "{report:?}");
    assert!(report.stderr.contains("port 8000 is served on 127.0.0.1:"), "{report:?}");
    // A program that reads its leased port and binds it on any address is not met by EADDRINUSE.
    // So is a plain socket (no SO_REUSEADDR of its own) asking for a fixed port on any address.
    workspace.write_file("leased.py", "import os, socket\np = int(os.environ['EARENDEL_TEST_PORTS'].split(',')[0])\ns = socket.socket()\ns.bind(('0.0.0.0', p))\ns.listen()\nt = socket.socket()\nt.bind(('', 5000))\nt.listen()\nprint(s.getsockname()[1] == p, t.getsockname()[1] != 5000)\n").unwrap();
    let report = sh(&mut workspace, "python3 leased.py");
    assert_eq!(report.stdout, "True True\n", "{report:?}");
}

/// Audit 2026-11-29: at the open level the checks (run_check, and the build and tests at finish)
/// still ran in the offline sandbox, so a test that worked as a command failed as a check. At the
/// open level a check runs like the open commands, and its report says so.
#[test]
fn checks_run_open_at_the_open_level() {
    let (_temp, top, mut workspace) = project(Terminal::Open);
    let secret = top.join("outside/secret.txt");
    let test = format!(
        "import unittest\n\nclass T(unittest.TestCase):\n    def test_reads_outside(self):\n        with open({:?}) as f:\n            self.assertEqual(f.read(), 'not for the job\\n')\n\nif __name__ == '__main__':\n    unittest.main()\n",
        secret.to_string_lossy()
    );
    workspace.write_file("tests/test_outside.py", &test).unwrap();
    let report = workspace.run("python_test", "tests", None, 120.0).unwrap();
    assert!(report.ok, "{report:?}");
    assert_eq!(report.backend, Some("open"), "{report:?}");
    // The same check at the protected level stays in the sandbox and cannot read it.
    workspace.set_terminal(Terminal::Protected);
    let report = workspace.run("python_test", "tests", None, 120.0).unwrap();
    assert!(!report.ok, "{report:?}");
    assert_eq!(report.backend, None, "{report:?}");
}

/// Audit 2026-11-29 (review): every reader of sources must take what the listing holds. A project
/// of thousands of files with a 300 KB source: the ZIP, the recipe and a second listing (from the
/// hash cache) all hold it.
#[test]
fn a_large_project_is_exported_and_detected_with_its_large_source() {
    let (_temp, top, mut workspace) = project(Terminal::Protected);
    let root = top.join("project");
    std::fs::create_dir_all(root.join("src")).unwrap();
    for i in 0..2500 {
        std::fs::write(root.join(format!("src/m{i:04}.js")), format!("export const v{i} = {i};\n")).unwrap();
    }
    let big = format!("// generated\nexport const table = \"{}\";\n", "x".repeat(300 * 1024));
    std::fs::write(root.join("src/big.js"), &big).unwrap();
    std::fs::write(root.join("package.json"), "{\"name\": \"big\", \"scripts\": {\"test\": \"node --test\"}}\n").unwrap();
    let started = std::time::Instant::now();
    assert_eq!(workspace.sources().unwrap().len(), 2502);
    let first = started.elapsed();
    let started = std::time::Instant::now();
    assert_eq!(workspace.sources().unwrap().len(), 2502);
    println!("listing: first {first:?}, again {:?}", started.elapsed());
    let recipe = workspace.write_recipe();
    assert!(recipe.is_ok(), "{recipe:?}");
    let export = workspace.export_source_zip("incomplete").unwrap();
    assert!(export.sources.iter().any(|(path, bytes, _)| path == "src/big.js" && *bytes == big.len() as u64), "the large source is in the ZIP");
    assert!(export.payload.windows(b"sources/src/big.js".len()).any(|w| w == b"sources/src/big.js"));
}

/// Review 2026-11-29: a shell or PHP file named after a secret (secrets.sh, credentials.php) holds the
/// values themselves. Left in the project by the person or a command, it is in no listing the model
/// reads and not in the download; deploy.sh and index.php are ordinary sources and are in both.
#[test]
fn a_secret_named_shell_or_php_file_is_neither_listed_nor_downloaded() {
    let (_temp, top, workspace) = project(Terminal::Protected);
    for (name, text) in [("secrets.sh", "export TOKEN=abc123\n"), ("deploy/credentials.php", "<?php $password = 'abc123';\n"),
                         ("deploy.sh", "echo deploy\n"), ("index.php", "<?php echo 1;\n")] {
        let path = top.join("project").join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    let sources: Vec<String> = workspace.sources().unwrap().into_iter().map(|r| r.path).collect();
    let others: Vec<String> = workspace.other_files().unwrap().into_iter().map(|r| r.path).collect();
    let listed: Vec<&String> = sources.iter().chain(others.iter()).collect();
    assert!(sources.contains(&"deploy.sh".to_string()) && sources.contains(&"index.php".to_string()), "{sources:?}");
    assert!(listed.iter().all(|p| !p.ends_with("secrets.sh") && !p.ends_with("credentials.php")), "{listed:?}");
    let zip = workspace.export_zip().unwrap();
    let names = |needle: &str| zip.windows(needle.len()).any(|w| w == needle.as_bytes());
    assert!(names("deploy.sh") && names("index.php"), "the ordinary sources are downloaded");
    assert!(!names("secrets.sh") && !names("credentials.php") && !names("abc123"), "the secret-named files are not");
}

/// Online, npm reaches a version the offline mirror's cache does not hold: the cache clone's registry
/// documents list only the mirror's versions (express 5.3.0), and must not hide the registry's.
/// Skipped offline, without npm or without the mirror's npm cache.
#[test]
fn npm_installs_a_version_the_mirror_lacks_when_online() {
    if !earendel_sandbox::registry_proxy::online() {
        eprintln!("the registries do not answer: skipped");
        return;
    }
    let has_cache = earendel_sandbox::toolchains::offline_packages().is_some_and(|p| p.join("npm/cache").is_dir());
    let (_temp, _top, mut workspace) = project(Terminal::Protected);
    workspace.set_registries(earendel_sandbox::registry_proxy::Reach::Auto);
    if !has_cache || !workspace.terminal_programs().contains_key("npm") {
        eprintln!("no npm or no npm cache in the mirror: skipped");
        return;
    }
    let report = sh(&mut workspace, "npm install --prefix build --no-audit --no-fund express@4.21.2 && node -e \"console.log(require('./build/node_modules/express/package.json').version)\"");
    assert!(report.ok && report.stdout.trim_end().ends_with("4.21.2"), "{report:?}");
}

/// What the person's own Terminal finds for `names` (a login and interactive zsh started from the
/// bare session variables, as Terminal.app starts it), asked here independently of the host.
fn persons_shell(script: &str) -> String {
    let home = std::env::var("HOME").unwrap();
    let mut command = std::process::Command::new("/bin/zsh");
    command.env_clear().env("HOME", &home).env("PATH", "/usr/bin:/bin:/usr/sbin:/sbin").args(["-li", "-c", script]);
    for key in ["USER", "LOGNAME", "SHELL", "TMPDIR", "LANG"] {
        if let Ok(value) = std::env::var(key) {
            command.env(key, value);
        }
    }
    let out = command.stdin(std::process::Stdio::null()).output().unwrap();
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    text.lines().filter(|l| l.starts_with('/')).collect::<Vec<_>>().join("\n")
}

/// Founder decision 2026-11-29: at the open level the job uses what is on the Mac, as an ordinary
/// terminal does. `node`, `python3`, `cargo` and the rest resolve exactly as in the person's own shell
/// (their PATH from ~/.zprofile and ~/.zshrc: Homebrew, rustup, nvm/asdf), not the host's copies or a
/// venv the host made; their home, the network, and the project folder as the working directory.
///
/// Proved on a home this test makes, never on this Mac's own shell set-up (check.sh runs with an
/// isolated HOME whose ~/.cargo is a link, and the open PATH keeps ~/.cargo/bin and Homebrew as usual
/// folders after the person's: equality over the real tools depended on this Mac's ~/.zprofile).
/// The person's environment is asked once per process, so each home runs in its own copy of this
/// test binary: one home whose ~/.zprofile and ~/.zshrc each put a folder of fake tools first, and
/// one with no startup files, where the system's tools are found.
#[test]
fn the_open_terminal_finds_tools_as_the_persons_shell_does() {
    const CASE: &str = "EARENDEL_TEST_PERSON_HOME_CASE";
    const NAME: &str = "the_open_terminal_finds_tools_as_the_persons_shell_does";
    if let Ok(case) = std::env::var(CASE) {
        return open_terminal_in_this_home(&case);
    }
    for case in ["startup-files", "bare"] {
        let home = Temp(std::env::temp_dir().join(format!("earendel-person-home-{}-{case}", std::process::id())));
        let _ = std::fs::remove_dir_all(&home.0);
        std::fs::create_dir_all(&home.0).unwrap();
        let home_dir = home.0.canonicalize().unwrap();
        if case == "startup-files" {
            // A login shell reads ~/.zprofile, an interactive one ~/.zshrc: one fake folder each.
            for (folder, file, tools) in [("profile-bin", ".zprofile", &["node", "npm", "brew", "earendel-profile-tool"][..]),
                                          ("rc-bin", ".zshrc", &["cargo", "rustc", "earendel-rc-tool"][..])] {
                let dir = home_dir.join(folder);
                std::fs::create_dir_all(&dir).unwrap();
                for tool in tools {
                    let path = dir.join(tool);
                    std::fs::write(&path, "#!/bin/sh\necho fake\n").unwrap();
                    std::fs::set_permissions(&path, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
                }
                std::fs::write(home_dir.join(file), format!("export PATH=\"$HOME/{folder}:$PATH\"\n")).unwrap();
            }
        }
        let out = std::process::Command::new(std::env::current_exe().unwrap())
            .args([NAME, "--exact", "--test-threads=1", "--nocapture"])
            .env("HOME", &home_dir)
            .env(CASE, case)
            .stdin(std::process::Stdio::null())
            .output()
            .unwrap();
        let text = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
        assert!(out.status.success() && text.contains("1 passed"), "home with {case}:\n{text}");
    }
}

/// The open terminal, in the home `HOME` names (made by the test above for `case`).
fn open_terminal_in_this_home(case: &str) {
    let home = std::env::var("HOME").unwrap();
    let (_temp, top, mut workspace) = project(Terminal::Open);
    let names = "command -v node python3 cargo rustc npm pip3 git clang brew ls earendel-profile-tool earendel-rc-tool 2>/dev/null; true";
    let expected = persons_shell(names);
    // A command that names Python first: the host makes no venv of its own at this level.
    let report = sh(&mut workspace, &format!("python3 -c 'print(1)' >/dev/null 2>&1; {names}"));
    assert!(report.ok, "{report:?}");
    let found = report.stdout.lines().filter(|l| l.starts_with('/')).collect::<Vec<_>>().join("\n");
    let found_lines: Vec<&str> = found.lines().collect();
    if case == "startup-files" {
        // Every tool the fake folders hold is found there, as the person's shell finds it: the open
        // level read both startup files, and their folders come before the Mac's own.
        assert_eq!(found, expected, "the open terminal finds what the person's shell finds");
        for (folder, tool) in [("profile-bin", "node"), ("profile-bin", "npm"), ("profile-bin", "brew"), ("profile-bin", "earendel-profile-tool"),
                               ("rc-bin", "cargo"), ("rc-bin", "rustc"), ("rc-bin", "earendel-rc-tool")] {
            let path = format!("{home}/{folder}/{tool}");
            assert!(found_lines.contains(&path.as_str()), "{path} not found: {found}");
        }
    } else {
        // No startup file: no fake tool, and the system's own tools, as the person's shell finds them.
        assert!(!found.contains("earendel-"), "{found}");
        assert!(found_lines.contains(&"/bin/ls"), "{found}");
        let system = |text: &str| text.lines().filter(|l| l.starts_with("/usr/bin/") || l.starts_with("/bin/")).map(str::to_owned).collect::<Vec<_>>();
        let system_found = system(&found);
        for line in system(&expected) {
            assert!(system_found.contains(&line), "{line} not found by the open terminal: {found}");
        }
    }
    assert!(!top.join("project/build/venv").exists(), "no venv of the host's Python in front of the person's python3");
    // The PATH is the person's own, in its order (the downloaded Node or Rust of Earendel, when there,
    // only after it), and the working directory is the project folder.
    let path = sh(&mut workspace, "printf '%s\\n' \"$PATH\"; pwd -P");
    let lines: Vec<&str> = path.stdout.lines().collect();
    // The person's folders in their order, each once (a shell's PATH may name one twice; an entry
    // that is no absolute folder, such as a literal ~/.dotnet/tools, finds nothing in either).
    let mut persons: Vec<String> = Vec::new();
    for dir in persons_shell("printf '%s\\n' \"$PATH\"").split(':').filter(|d| d.starts_with('/')) {
        if !persons.iter().any(|d| d == dir) {
            persons.push(dir.to_owned());
        }
    }
    if case == "startup-files" {
        assert_eq!(persons[..2], [format!("{home}/rc-bin"), format!("{home}/profile-bin")], "{persons:?}");
    }
    let open: Vec<&str> = lines[0].split(':').collect();
    assert_eq!(open[..persons.len()], persons.iter().map(String::as_str).collect::<Vec<_>>()[..], "{}", lines[0]);
    assert_eq!(lines[1], top.join("project").to_string_lossy());
}

/// Keep this line harmless even if the scope check regresses. The only possible
/// side effect is a marker inside our disposable project.
#[test]
fn project_scope_preflights_shell_and_npm_tests_before_running_any_of_them() {
    for level in [Terminal::Open, Terminal::Protected] {
        let (_temp, top, mut workspace) = project(level);
        let root = top.join("project");
        workspace.write_file("tests/a.sh", "touch ran\n").unwrap();
        workspace.write_file("tests/b.sh", "cd ../outside && pwd\n").unwrap();
        let check = workspace.run("shell_test", "", None, 30.0).unwrap();
        assert_eq!(check.reason.as_deref(), Some("command_path_outside_project"), "{level:?}: {check:?}");
        assert!(!root.join("ran").exists(), "no earlier script ran");
        workspace.write_file("tests/b.sh", "cd tests && test -f a.sh\n").unwrap();
        let check = workspace.run("shell_test", "", None, 30.0).unwrap();
        assert!(check.ok && root.join("ran").exists(), "{level:?}: {check:?}");
        if level == Terminal::Open {
            workspace.write_file("package.json", r#"{"scripts":{"pretest":"touch ran-npm && cd ../outside","test":"echo ok"}}"#).unwrap();
            let check = workspace.run("node_test", "", None, 30.0).unwrap();
            assert_eq!(check.reason.as_deref(), Some("command_path_outside_project"), "{check:?}");
            assert!(!root.join("ran-npm").exists());
            workspace.write_recipe().unwrap();
            let recipe = workspace.run_recipe("test", None, 30.0).unwrap();
            assert_eq!(recipe.reason.as_deref(), Some("command_path_outside_project"), "{recipe:?}");
            assert!(!root.join("build/recipe-src/ran-npm").exists());
        }
    }
}
