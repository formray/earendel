use super::*;

/// The tool loop's own attributes (ToolLoopJob.__init__ and those set later by the job).
/// Check failures that say the check does not apply to the delivery: they never send work back.
pub const NOT_APPLICABLE: [&str; 6] = ["file_missing", "missing_file", "missing_script", "no_page", "missing_static_file", "ambiguous_static_file"];
/// The end of every refusal the rule allows: one edit, then delivery as it is.
pub const REWORK_NOTE: &str = "Change only what failed, with apply_edit on the existing file: do not rewrite it. This is the only time the work comes back: after the next finish it is delivered as it is.";

/// During a rework, an existing file this long is changed with apply_edit, not rewritten.
pub const EDIT_REQUIRED_LINES: usize = 40;
/// From this size a whole rewrite costs a minute or more of generation; below it, seconds.
pub const LONG_REWRITE_BYTES: usize = 6000;
/// Whole rewrites of one file refused in a job before one is taken: a long file, a shorter one.
/// A refusal the model cannot act on (its apply_edit does not find the lines) must end
/// (collaudo-f72833bb 2026-11-26: twelve refusals in a row on a 2 KB script).
pub const LONG_REWRITE_REFUSALS: usize = 3;
pub const SHORT_REWRITE_REFUSALS: usize = 1;
/// Lines of the current file a missed apply_edit shows when nothing in the file looks like its `old`.
pub const EDIT_MISS_LINES: usize = 80;

/// The person's latest message (the last follow-up of a continued request, else the request) asks
/// for a whole rewrite: «riscrivi», «rewrite», «start over», «from scratch», or «da capo»/«da zero»
/// with a redo verb («rifai», «ricomincia», «riparti», «ricrea»). Generic words, Italian and English;
/// a reason the model writes itself never counts.
pub fn person_asked_rewrite(request: &str) -> bool {
    let latest = earendel_core::developer_intent::after_follow(request);
    let text = latest.to_lowercase();
    let has = |words: &[&str]| words.iter().any(|w| text.contains(w));
    has(&["riscriv", "rewrite", "re-write", "start over", "start again", "from scratch"])
        || (has(&["da capo", "da zero"]) && has(&["rifa", "rifà", "ricomincia", "riparti", "ricrea"]))
}

/// `cargo build`, `cargo test`, `cargo run [-- args]` (with `cd` or flags before them): the verb and
/// what follows `--` for run. None for anything else.
pub fn cargo_verb(command: &str) -> Option<(&'static str, String)> {
    let tail = command.trim().rsplit("&&").next()?.trim();
    let mut words = tail.split_whitespace();
    if words.next()? != "cargo" {
        return None;
    }
    let verb = words.find(|w| !w.starts_with('-'))?;
    let verb = match verb { "build" | "b" => "build", "test" | "t" => "test", "run" | "r" => "run", "check" => "build", _ => return None };
    let rest = tail.split_once(" -- ").map(|(_, r)| r.trim().to_string()).unwrap_or_default();
    Some((verb, rest))
}

/// check_web's steps as a refusal lists them, one line each (football on build 23: three refusals in a row).
pub const WEB_STEPS_HELP: &str = "Steps (at most 10), target optional unless said: click {\"action\":\"click\",\"target\":\"GIOCA\"} (no target: the page's drawing); type {\"action\":\"type\",\"target\":\"Nome\",\"text\":\"Ada\"} (target required); press a key {\"action\":\"press\",\"text\":\"Space\"} (Enter, ArrowLeft…, a letter); hold a key {\"action\":\"hold\",\"text\":\"ArrowUp\",\"seconds\":2}; drag {\"action\":\"drag\",\"target\":\"\",\"text\":\"100,0\"}; wait {\"action\":\"wait\",\"seconds\":3} (consecutive waits share 5 s), wait_for (text: visible words, seconds: timeout, 50 s shared by waits and holds).";

/// The numbers a page shows before and after, in order, and those that differ («0-0 → 0-3»), or
/// «nothing changed (0:04)» when a page with numbers shows the same ones. None without numbers.
pub fn number_changes(before: &str, after: &str) -> Option<String> {
    let numbers = |t: &str| -> Vec<String> {
        pycompat::pyre!(r"\d+(?:[:.,\-]\d+)*").findall(t).iter().map(|m| m.one().to_string()).take(12).collect()
    };
    let (a, b) = (numbers(before), numbers(after));
    if a.is_empty() && b.is_empty() {
        return None;
    }
    if a == b {
        return Some(format!("nothing changed ({})", text::head(&a.join(" "), 80)));
    }
    if a.len() == b.len() {
        let moved: Vec<String> = a.iter().zip(&b).filter(|(x, y)| x != y).map(|(x, y)| format!("{x} → {y}")).collect();
        return Some(moved.join(", "));
    }
    Some(format!("{} → {}", text::head(&a.join(" "), 80), text::head(&b.join(" "), 80)))
}

/// Runs of the model's own kept for the delivery's facts.
pub const RAN_KEPT: usize = 6;

/// The protected terminal lists up to 1024 sources: an answer names at most LISTED of them, so a
/// small model's context is not filled with paths (audit 2026-11-29).
pub const LISTED: usize = 256;

/// What an answer says about the paths it leaves out.
pub fn more_note(more: usize) -> String {
    format!("{more} more files are not shown: find them with search_files and a glob.")
}

/// Which of `paths` an answer names: all of them up to LISTED; past it the LISTED shallowest, in
/// their given order, so a top-level main.py is not hidden behind 300 files under data/.
pub fn listed_mask(paths: &[&str]) -> Vec<bool> {
    listed_mask_by_depth(paths.iter().map(|path| path.matches('/').count()))
}

pub(super) fn listed_mask_by_depth(depths: impl ExactSizeIterator<Item = usize>) -> Vec<bool> {
    let count = depths.len();
    if count <= LISTED {
        return vec![true; count];
    }
    // Original position breaks ties. Only membership matters, since the caller emits in input order.
    let mut ranked: Vec<_> = depths.enumerate().map(|(index, depth)| (depth, index)).collect();
    let (shown, _, _) = ranked.select_nth_unstable(LISTED);
    let mut mask = vec![false; count];
    for &(_, index) in shown.iter() {
        mask[index] = true;
    }
    mask
}

/// `paths` cut by [`listed_mask`], with the note as a last entry when some are left out.
pub(super) fn listed_paths(paths: Vec<String>) -> Vec<String> {
    let mask = listed_mask(&paths.iter().map(String::as_str).collect::<Vec<_>>());
    let more = mask.iter().filter(|shown| !**shown).count();
    let mut shown: Vec<String> = paths.into_iter().zip(mask).filter_map(|(p, keep)| keep.then_some(p)).collect();
    if more > 0 {
        shown.push(format!("({})", more_note(more)));
    }
    shown
}

/// A failed run's output with the numbers that change from run to run blanked (durations, a
/// file's line and column, ports, addresses) and empty lines dropped, hashed: two runs failing the
/// same way have the same signature, while «expected 212, got 211» and «got 213» do not. Lines
/// beside an excerpt's cut are left out, since where a cut falls depends on the output's length.
/// Empty for an empty output.
pub fn failure_signature(output: &str) -> String {
    let duration = pycompat::pyre!(r"(?i)\b\d+(?:\.\d+)?\s?(?:ms|µs|us|ns|s|sec|secs|seconds|secondi)\b");
    let timing = pycompat::pyre!(r"(?i)\b(duration_ms|duration|elapsed|took|time)([\s:=]+)\d+(?:\.\d+)?");
    let place = pycompat::pyre!(r"([A-Za-z0-9_.)\]]):\d+(?::\d+)?");
    let address = pycompat::pyre!(r"\b0x[0-9a-fA-F]+\b");
    let blank = |l: &str| {
        let l = duration.sub("#", l, 0);
        let l = timing.sub("\\1\\2#", &l, 0);
        let l = place.sub("\\1:#", &l, 0);
        address.sub("0x#", &l, 0)
    };
    let omitted = pycompat::pyre!(r"^\[\.\.\. \d+ bytes omitted");
    let lines: Vec<String> = output.lines().map(|l| if omitted.is_search(l.trim()) { "[... # bytes omitted".to_string() } else { blank(l.trim()) }).collect();
    let cut = |i: usize| lines.get(i).is_some_and(|l| l.starts_with("[... # bytes omitted"));
    let kept: Vec<&str> = (0..lines.len())
        .filter(|&i| !lines[i].is_empty() && !cut(i) && !(i > 0 && cut(i - 1)) && !cut(i + 1))
        .map(|i| lines[i].as_str())
        .collect();
    if kept.is_empty() {
        return String::new();
    }
    text::sha256_hex(kept.join("\n").as_bytes())
}

/// What a failed run waited for in vain, when its output shows it: the first line naming a timeout,
/// and failing tests that each lasted about as long as one another (at least a second each), the
/// length of a wait written in the test. None when the output shows neither.
/// A run that failed because its program could not listen on a port: what the job's sandbox allows,
/// said with the failure (collaudo-f72833bb 2026-11-26, an Express API with tests on real endpoints:
/// «listen EPERM: operation not permitted 127.0.0.1» eight times, 22 minutes; the rule was only in
/// a skill the model had not read).
pub fn listen_note(output: &str) -> Option<&'static str> {
    let denied = output.contains("listen EPERM")
        || (output.contains("Operation not permitted") && ["bind", "listen", "TcpListener", "server_bind"].iter().any(|w| output.contains(w)));
    denied.then_some("Not a fault of the code: in this sandbox a server may listen only on 127.0.0.1 at the ports listed in the environment variable EARENDEL_TEST_PORTS (three numbers separated by commas). A Node or Python server that asks for another port on 127.0.0.1, localhost or any address is served on one of them (it says which on stderr); a server in another language, or on another address, must take its port from that variable. Read the port from it in the tests (and let the program take its port from PORT or an argument), keeping a default for the person's Mac, where any port works.")
}

/// A run the sandbox stopped before it exited. Founder decision 2026-11-29: no wall clock cuts a run
/// that prints or computes; the sandbox stops only one that printed nothing and used no CPU for
/// [`earendel_sandbox::runs::IDLE_STOP_S`] (`reason` idle_stopped), and the job's own end stops what
/// is left. Collaudo-02b1e52a n3: three `node_test` runs whose tests had all failed within 8 s never
/// exited because the server the test file started was still listening, and the answer said only
/// `exit_code: -9`. The note says why the run was stopped, names the line of what stayed open when the
/// output shows one, and how to end it.
pub fn still_open_note(output: &str, timed_out: bool, reason: Option<&str>) -> Option<String> {
    if !timed_out {
        return None;
    }
    let idle = reason == Some(earendel_sandbox::exec::IDLE_STOPPED);
    let why = if idle {
        format!(
            "The run never exited: it printed nothing and used no CPU for {} s, so the sandbox stopped it (a run that prints or computes is never stopped); the output above is all it printed.",
            earendel_sandbox::runs::IDLE_STOP_S.round() as i64
        )
    } else {
        "The run never exited before the job's time ran out, so the sandbox stopped it; the output above is all it printed.".to_string()
    };
    let server = pycompat::pyre!(r"(?i)(listening|running|started|serving|server).{0,60}(port\b|:\d{2,5}\b)|https?://(localhost|127\.0\.0\.1)(:\d+)?");
    let line = output.lines().map(str::trim).find(|l| server.is_search(l)).map(|l| text::head(l, 160).to_string());
    Some(match line {
        Some(line) => format!(
            "{why} A server it started was still open («{line}»): a test must close what it starts when it is done (for example server.close() in an after or teardown hook), and a program meant to keep running is started with run_command background=\"true\", read and ended with command_status (stop=\"true\")."
        ),
        None if idle => format!(
            "{why} It was waiting for something that never came: input (pass it with stdin), a server or a timer it started and never closed, or a lock. Close what the program or test starts when it is done; a program meant to keep running is started with run_command background=\"true\"."
        ),
        None => format!("{why} To finish within the job, narrow the run (one test file or one test, one build target) or split the work."),
    })
}

pub fn waited_note(output: &str) -> Option<String> {
    let timeout = pycompat::pyre!(r"(?i)time[ds]?\s?out|timed out|scadut");
    let line = output.lines().map(str::trim).find(|l| timeout.is_search(l)).map(|l| text::head(l, 160).to_string());
    let duration = pycompat::pyre!(r"\((\d+(?:\.\d+)?)\s?(ms|s)\)\s*$");
    let failing = pycompat::pyre!(r"^(?:✖|not ok\b|FAIL\b|FAILED\b|test .* FAILED)");
    let mut seen = BTreeSet::new();
    let mut seconds: Vec<f64> = Vec::new();
    for l in output.lines().map(str::trim) {
        if !failing.is_search(l) || !seen.insert(l.to_string()) {
            continue;
        }
        if let Some(m) = duration.search(l) {
            let value: f64 = m.group(1).and_then(|v| v.parse().ok()).unwrap_or(0.0);
            seconds.push(if m.group(2) == Some("ms") { value / 1000.0 } else { value });
        }
    }
    let (low, high) = seconds.iter().fold((f64::MAX, 0.0f64), |(lo, hi), v| (lo.min(*v), hi.max(*v)));
    let alike = seconds.len() >= 2 && low >= 1.0 && high <= low * 1.05;
    let mut parts = Vec::new();
    if let Some(line) = &line {
        parts.push(format!("What did not happen in time: «{line}»."));
    }
    if alike {
        parts.push(format!(
            "{} failing tests each ran about {:.1} s, the length of a wait in the test: something it waits for never comes.",
            seconds.len(),
            (low + high) / 2.0
        ));
    }
    if parts.is_empty() {
        return None;
    }
    parts.push("Run the program alone with run_command and read what it prints before editing the test again.".into());
    Some(parts.join(" "))
}

/// The share of the time left at the first turn kept for the final pass at the time limit, and its
/// cap: room for the host's checks to start and the files to go out, without taking turns away.
pub const LIMIT_RESERVE_SHARE: f64 = 0.08;
pub const LIMIT_RESERVE_MAX_S: f64 = 120.0;
/// Seconds granted past the deadline to export what is there when the limit pass itself ran out.
pub const LIMIT_GRACE_S: f64 = 15.0;

/// A foreground command's outcome ([`Job::run_or_hand_over`]): its result, or what the model reads
/// about a run moved to the background.
pub enum Ran {
    /// The result, and the run's handle when it ran as a run to hand over (its whole output stays
    /// readable with command_status).
    Done(Value, Option<std::sync::Arc<dyn crate::jobs_host::Background>>),
    Moved(Value),
}

/// The reason a turn ends when the engine named a write_file the rewrite rule refuses
/// ([`Job::refuse_rewrite_early`]).
pub const EARLY_REFUSAL: &str = Reason::RewriteRefusedEarly.as_str();

/// The host's own previews of the program (its earlier output on the person's file, its run after an
/// edit): bounded, so a slow program is not run to its end automatically; the model's own commands
/// have no such bound.
pub const PREVIEW_S: i64 = 60;

/// Ended runs whose whole output command_status can still read ([`Job::keep_output`]).
pub const KEPT_OUTPUTS: usize = 3;

/// `finish` calls refused for a project with no source before the job ends (collaudo-f72833bb e5: four,
/// with no way to write, until the turn limit).
pub const SOURCE_REFUSALS: usize = 3;

/// What to use when no vision model can look at an image (view_image is then no longer offered).
pub(super) const VISION_INSTEAD: &str = "No vision model can look at images in this job: do not call view_image again. For a page, check_web returns the text it shows, its controls and `drawing` (what each canvas really shows). For an image the program wrote (a chart), check the data that made it by running the program or reading its output; the text in the image, when there is some, is in `text`.";

/// Refusals after which the same call is expected again: three say «call it again» or wait for a
/// background command to end, and `edit_required` ends only by its own count of refusals. The repeat
/// guard does not keep such a call as seen (audit 2026-11-29: the retry the host asked for was
/// answered `repeated_call`).
pub const RETRY_INVITED: [&str; 5] = ["second_implementation", "file_of_the_shown_run", "background_running", "edit_required", "run_only"];

/// The extensions of a picture, video or sound, a database, an archive or a binary data file a media
/// request's job makes (the host hands the same kinds to the chat: developer_runtime `media_type`).
pub const MEDIA_EXTENSIONS: [&str; 32] = ["png", "jpg", "jpeg", "gif", "webp", "svg", "bmp", "tif", "tiff", "ico", "mp4", "m4v", "mov", "webm",
    "wav", "mp3", "ogg", "flac", "m4a", "aiff", "aif", "db", "sqlite", "sqlite3", "zip", "tar", "gz", "tgz", "7z", "parquet", "npy", "bin"];

/// The opening's line for a request to make a picture, a chart, a GIF, a sound or a video (live test
/// 2026-11-30, item 8), a database, an archive or a binary file (item 19): the file is what the person
/// wants; the delivery hands it to the chat, and the finish summary answers the rest of the request.
pub const MEDIA_NOTE: &str = "<deliverable>The person wants the file itself (for example a picture, a chart, a GIF, a sound, a video, a database, an archive or a binary file). Write one short script that writes that file in the project folder, run it once, and call finish naming the file. No tests, command-line options, extra copies or image viewing unless the request asks for them: at finish the host checks the file exists, has the right type and is not empty, and gives it to the person in the chat. If the request also asks something about the file (for example how to open it), answer it in the finish summary.</deliverable>";

/// The opening's line, at the open level, naming the one Python environment kept for the chat's media
/// requests (live test 2026-11-30, item 8 «redo»: each chart made its own .venv and installed matplotlib
/// after three turns finding out it was missing). Ordinary commands only; what is installed stays. The
/// path is only ever written quoted, as a command that runs as written (job-speed timelines, row 4: a
/// bare `path` attribute was copied unquoted, exit 127 on «Application Support»), with the packages
/// installed there now, so no turn is spent probing for them.
pub fn media_env_note(kept: &std::path::Path) -> String {
    let python = format!("\"{}/bin/python3\"", kept.to_string_lossy());
    let has = if kept.join("bin/python3").exists() {
        let packages = kept_packages(kept);
        format!("Installed there: {}.", if packages.is_empty() { "nothing beyond pip".to_string() } else { packages.join(", ") })
    } else {
        format!("Create it first with python3 -m venv \"{}\".", kept.to_string_lossy())
    };
    format!(
        "<python_env>Pictures, sounds and videos: run the script with {python} (with the quotes: the path has a space). {has} Install what is missing with {python} -m pip install NAME; it stays for the next request, no .venv in the project.</python_env>"
    )
}

/// The distributions installed in the kept environment (`lib/python*/site-packages/NAME-VERSION.dist-info`),
/// sorted, pip and setuptools left out.
fn kept_packages(kept: &std::path::Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(kept.join("lib")).into_iter().flatten().flatten()
        .filter(|python| python.file_name().to_string_lossy().starts_with("python"))
        .flat_map(|python| std::fs::read_dir(python.path().join("site-packages")).into_iter().flatten().flatten())
        .filter_map(|entry| {
            let file = entry.file_name().to_string_lossy().to_string();
            let name = file.strip_suffix(".dist-info")?.rsplit_once('-')?.0.to_string();
            (!matches!(name.to_ascii_lowercase().as_str(), "pip" | "setuptools" | "wheel")).then_some(name)
        })
        .collect();
    names.sort_by_key(|n| n.to_ascii_lowercase());
    names.dedup();
    names
}

/// Turns in a row that change nothing before the job delivers what it has (see `run_turns`).
pub const NO_PROGRESS_TURNS: usize = 8;

/// Turns in a row that change no file, once the program is written and every check run so far passed
/// at its latest run, before the job delivers what it has with the facts of what ran (see `run_turns`).
pub const QUIET_TURNS_AFTER_PASS: usize = 4;

/// What a test profile runs, as the sandbox runs it (crates/sandbox/src/runs.rs `commands_for_with`),
/// for the opening's `<check_commands>`; `open`: at the open level, where a check runs the project's
/// own commands.
pub fn check_runs(profile: &str, open: bool) -> Option<&'static str> {
    Some(match CheckProfile::from_name(profile)? {
        CheckProfile::NodeTest if open => "node_test runs `npm test` when package.json has a test script, else jest or vitest when installed, else `node --test` on every *.test.js, *.test.cjs, *.test.mjs; at least 1 test must run, none fail.",
        CheckProfile::PythonTest if open => "python_test runs pytest -q on tests/ with the project's venv (.venv or venv) when it has pytest, else python3 -m unittest discovery in tests/; at least 1 test must run, none fail.",
        CheckProfile::NodeTest => "node_test runs jest (or vitest) from the project root when it is installed in node_modules/ or build/node_modules/ and the tests use it (any *.test.js or *.spec.js, tests/), else `node --test` on every *.test.js, *.test.cjs, *.test.mjs; it passes when at least 1 test ran and none failed.",
        CheckProfile::PythonTest => "python_test runs pytest -q on tests/ when build/venv has pytest, else unittest discovery in tests/; the project root is on sys.path; at least 1 test must run, none fail.",
        CheckProfile::RustTest => "rust_test compiles main.rs with --test and runs it; at least 1 test must run, none fail.",
        CheckProfile::CargoTest => "cargo_test runs cargo test; at least 1 test must run, none fail.",
        CheckProfile::ShellTest => "shell_test runs each script in tests/; every one must exit 0.",
        CheckProfile::NodeCheck | CheckProfile::PythonCheck | CheckProfile::RustBuild | CheckProfile::CargoBuild | CheckProfile::ShellCheck | CheckProfile::Diagnose | CheckProfile::LaunchGui | CheckProfile::LaunchCli
        | CheckProfile::ScriptSyntax | CheckProfile::CheckWeb | CheckProfile::CheckStaticFile | CheckProfile::CheckMedia | CheckProfile::Recipe | CheckProfile::SqliteMigrate => return None,
    })
}

/// The offline mirror's packages that the request names, for the job's runtime, and where the full
/// list is (`commands()["mirror_manifest"]`); None without a mirror or for a runtime with no ecosystem.
pub(super) fn mirror_note(facts: &Value, runtime: &str, request: &str) -> Option<String> {
    let manifest_path = facts["mirror_manifest"].as_str()?;
    let ecosystem = match runtime {
        "node" => "npm",
        "python" => "python",
        "rust" => "crates",
        _ => return None,
    };
    let manifest: Value = serde_json::from_slice(&std::fs::read(manifest_path).ok()?).ok()?;
    let named = earendel_sandbox::toolchains::mirror_packages_named(&manifest, ecosystem, request, 12);
    let has = if named.is_empty() { String::new() } else { format!(" It holds what the request names: {}.", named.join(", ")) };
    let per = if ecosystem == "python" { ", one list per Python" } else { "" };
    Some(format!(
        "<packages>The offline mirror's full list is $EARENDEL_OFFLINE_PACKAGES/manifest.json (key \"{ecosystem}\": entries with name and version{per}).{has} install_package (name, ecosystem) installs one of them.</packages>"
    ))
}

/// A call that did something: it ran and answered (a failed command that ran counts), and was neither
/// refused (`reason`), nor not executed, nor an unchanged plan.
pub(super) fn made_progress(result: &Value) -> bool {
    let ok = py::truthy(get(result, "ok"));
    // A run that answered with its output is work done, even when it failed with a reason (check_web
    // step_failed, run_check no_test_summary): replay of the 2026-11-24/26 journals.
    let ran = ["stdout", "stderr", "steps", "text"].iter().any(|k| py::truthy(get(result, k)));
    (ok && !py::truthy(get(result, "unchanged"))) || (!ok && (get(result, "reason").is_null() || ran))
}

/// `summary` cut to at most `max` UTF-16 units (the limit's unit), with an ellipsis.
pub(super) fn cut_summary(summary: &str, max: usize) -> String {
    let mut out = String::new();
    let mut units = 0;
    for c in summary.chars() {
        if units + c.len_utf16() > max.saturating_sub(1) {
            break;
        }
        units += c.len_utf16();
        out.push(c);
    }
    format!("{}…", out.trim_end())
}

/// A command that installs Python libraries with pip («pip install x», «python3 -m pip install …»).
pub fn pip_install(command: &str) -> bool {
    let words: Vec<&str> = command.split_whitespace().collect();
    words.windows(2).any(|w| {
        let program = w[0].rsplit('/').next().unwrap_or(w[0]);
        (program == "pip" || program == "pip3") && w[1] == "install"
    }) || words.windows(3).any(|w| w[0] == "-m" && (w[1] == "pip" || w[1] == "pip3") && w[2] == "install")
}

/// Recognize a categorical dependency constraint in the original request.
/// Leave conditional requests and explicit exceptions to the normal terminal policy.
fn stdlib_only(request: &str) -> bool {
    let mut required = false;
    for clause in request.to_lowercase().split(['.', ',', ';', ':', '\n', '!', '?']) {
        let words: Vec<_> = clause.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect();
        let has = |terms: &[&str]| words.iter().any(|w| terms.contains(w));
        if has(&["except", "unless", "tranne", "eccetto", "salvo", "eccezione", "preferably", "preferibilmente"])
            || words.windows(2).any(|p| matches!(p, ["if", "possible"] | ["se", "possibile"])) {
            return false;
        }
        let negated = |prefix: &[&str]| prefix.iter().any(|w| matches!(*w, "not" | "don" | "non" | "senza" | "without" | "prefer" | "preferisco"));
        if has(&["test", "tests", "testing"]) && !negated(&words)
            && has(&["may", "can", "allowed", "permitted", "puoi", "ammesso", "ammessa", "ammessi", "ammesse",
                     "consentito", "consentita", "consentiti", "consentite", "permesso", "permessa", "permessi", "permesse"]) {
            return false;
        }
        let terms = words.into_iter().filter(|w| !matches!(*w, "the" | "la" | "le" | "use" | "python" | "python3" | "s"))
            .collect::<Vec<_>>().join(" ").replace("standard library", "stdlib")
            .replace("libreria standard", "stdlib").replace("librerie standard", "stdlib");
        let terms: Vec<_> = terms.split_whitespace().collect();
        let only = |w: &str| matches!(w, "only" | "exclusively" | "solely" | "solo" | "sola" | "sole" | "soltanto" | "esclusivamente" | "unicamente");
        // "Without installing packages" after a positive constraint reinforces it.
        required |= terms.windows(2).enumerate().any(|(i, p)| {
            ((p[0] == "stdlib" && only(p[1])) || (only(p[0]) && p[1] == "stdlib")) && !negated(&terms[..i])
        });
    }
    required
}

/// Check direct pip invocations, including a virtual environment activated
/// earlier on the same line. Quoted examples and comments are not installs.
fn invokes_pip_install(command: &str) -> bool {
    if !command.contains("pip") || !command.contains("install") {
        return false;
    }
    let line = dt::without_comments(command).replace([';', '&', '|', '\n'], " ; ");
    let Ok(words) = pycompat::shlex::split(&line, false) else { return false };
    words.split(|w| w == ";").any(|part| {
        let Some(program) = part.iter().find(|w| !w.contains('=') && !matches!(w.as_str(), "env" | "command" | "exec")) else { return false };
        let name = program.rsplit('/').next().unwrap_or(program);
        let command = part.join(" ");
        (matches!(name, "pip" | "pip3" | "uv") || (name.starts_with("python") && part.iter().any(|w| w == "-m")))
            && pip_install(&command) && !dt::asks_help(&command)
    })
}

impl Job {
    pub(super) fn violates_python_stdlib(&self, h: &Host<'_>, tool: &str, args: &Value) -> bool {
        self.inputs.runtime() == Some(Runtime::Python) && match tool {
            "run_command" | "try_input_variants" => args["command"].as_str().is_some_and(invokes_pip_install),
            "install_package" => h.workspace.terminal() != "open" && matches!(args["ecosystem"].as_str(), None | Some("" | "pip" | "python")),
            _ => false,
        } && self.inputs.request().is_some_and(stdlib_only)
    }
}

/// A pip install that would put the library somewhere the project's Python does not look.
pub fn pip_elsewhere(command: &str) -> bool {
    command.split_whitespace().any(|w| matches!(w, "--target" | "-t" | "--user" | "--prefix" | "--root") || w.starts_with("--target=") || w.starts_with("--prefix=") || w.starts_with("--root="))
}

/// «Chiedi»: what a command line names that is outside the project, before it runs: "network" for
/// a program that only talks to another machine, "folder" for a path in the home folder, on
/// another volume or in the shared temporary folder. `root` is the project folder with its final /.
pub fn goes_outside(command: &str, root: &str) -> Option<&'static str> {
    let words: Vec<&str> = command
        .split(|c: char| c.is_whitespace() || matches!(c, ';' | '|' | '&' | '(' | ')' | '<' | '>' | '`' | '=' | '"' | '\''))
        .filter(|w| !w.is_empty())
        .collect();
    let base = |w: &str| w.rsplit('/').next().unwrap_or(w).to_string();
    // A client that talks to this Mac only (the job's own server on a leased port) stays inside.
    let local = |w: &str| ["127.0.0.1", "localhost", "[::1]"].iter().any(|host| w.contains(host));
    let only_local = words.iter().any(|w| local(w)) && !words.iter().any(|w| w.contains("://") && !local(w));
    for (i, word) in words.iter().enumerate() {
        let program = base(word);
        if matches!(program.as_str(), "ssh" | "scp" | "sftp" | "rsync" | "ftp" | "brew") && !word.contains('.') {
            return Some("network");
        }
        if matches!(program.as_str(), "curl" | "wget" | "nc" | "ncat" | "telnet" | "ping") && !word.contains('.') && !only_local {
            return Some("network");
        }
        if program == "git" && words.get(i + 1).is_some_and(|next| matches!(*next, "clone" | "fetch" | "pull" | "push" | "ls-remote")) {
            return Some("network");
        }
        if word.contains("://") && !local(word) && !word.starts_with("file://") {
            return Some("network");
        }
    }
    let outside = |w: &str| {
        let in_project = !root.is_empty() && root != "/" && (w.starts_with(root) || w == root.trim_end_matches('/'));
        !in_project && (w.starts_with('~') || w.starts_with("$HOME") || w.starts_with("${HOME}") || ["/Users/", "/Volumes/", "/tmp", "/private/tmp", "/private/var/", "/var/"].iter().any(|p| w.starts_with(p)))
    };
    words.iter().any(|w| outside(w)).then_some("folder")
}

/// What a failed command's output shows of the protected terminal's wall: "folder" (a read or a
/// write refused), "network" (no host reached) or "install" (a library that is not in the offline
/// mirror). None when the failure is the program's own.
pub fn wall_sign(output: &str) -> Option<&'static str> {
    wall_sign_in(output, "")
}

/// [`wall_sign`] for the project at `root` (with its final /). «Operation not permitted» is the folder
/// wall only when the message names an absolute path outside the project (not a device file): the
/// sandbox answers EPERM for a refused port, a semaphore, a signal or a device too (audit 2026-11-29),
/// and those are not solved by leaving the project. A refused port is [`listen_note`]'s alone.
pub fn wall_sign_in(output: &str, root: &str) -> Option<&'static str> {
    let lower = output.to_lowercase();
    let any = |signs: &[&str]| signs.iter().any(|s| lower.contains(s));
    // The registry proxy's refusal of a host not on its list, as the tools print it (captured in the
    // protected sandbox, 2026-11-29): pip and npm show its reason (sandbox registry_proxy::REFUSED),
    // curl, git and cargo «CONNECT tunnel failed, response 403». Before the install signs: pip
    // pointed at another index ends with «no matching distribution» too.
    if any(&["forbidden by earendel", "method not allowed by earendel", "connect tunnel failed, response 403", "tunnel connection failed: 403"]) {
        return Some("network");
    }
    if any(&["no matching distribution found", "could not find a version that satisfies", "enotcached", "no matching package named", "failed to select a version for the requirement"]) {
        return Some("install");
    }
    // The resolver's codes as written (in lower case «FileNotFoundError» holds «enotfound»).
    if any(&["could not resolve host", "couldn't resolve host", "name or service not known", "nodename nor servname provided", "temporary failure in name resolution",
             "network is unreachable", "failed to connect to", "urlopen error"]) || output.contains("ENOTFOUND") || output.contains("EAI_AGAIN") {
        return Some("network");
    }
    if listen_note(output).is_some() || terminal_limit_note(output).is_some() {
        return None;
    }
    // An absolute path that starts a word: «build/x» or «data/out.txt» is inside the project. The
    // project folder is taken out of each line first, since it may hold a space (review 2026-11-29: the
    // default «~/Library/Application Support/Earendel/Projects/…» was cut at the space).
    let path = pycompat::pyre!(r"(?:^|[\s'\x22(=])(/[^\s'\x22:,)]+)");
    let outside = output
        .lines()
        .filter(|line| line.to_lowercase().contains("operation not permitted"))
        .map(|line| without_project(line, root))
        .flat_map(|line| path.finditer(&line).into_iter().filter_map(|m| m.group(1).map(str::to_string)).collect::<Vec<_>>())
        .any(|p| !p.starts_with("/dev/"));
    outside.then_some("folder")
}

/// `line` with the project folder `root` (with its final /) taken out: «root/x» becomes «x», and the
/// folder itself, where nothing continues its name (not «…/app2»), becomes «.». An empty root or «/»
/// takes nothing out.
fn without_project(line: &str, root: &str) -> String {
    if root.is_empty() || root == "/" {
        return line.to_string();
    }
    let line = line.replace(root, "");
    let bare = root.trim_end_matches('/');
    let mut out = String::with_capacity(line.len());
    let mut rest = line.as_str();
    while let Some(at) = rest.find(bare) {
        let after = &rest[at + bare.len()..];
        out.push_str(&rest[..at]);
        if after.chars().next().is_none_or(|c| matches!(c, ':' | '\'' | '"' | ',' | ')')) {
            out.push('.');
        } else {
            out.push_str(bare);
        }
        rest = after;
    }
    out.push_str(rest);
    out
}

/// The library a failed install names as missing (npm's registry request, pip's and cargo's own words).
pub fn missing_library(output: &str) -> Option<String> {
    let after = |mark: &str| {
        let rest = &output[output.find(mark)? + mark.len()..];
        let name: String = rest.trim_start_matches(['`', '\'', '"', ' ']).chars().take_while(|c| c.is_ascii_alphanumeric() || "-_.@/".contains(*c)).collect();
        let name = name.trim_end_matches('.').to_string();
        (!name.is_empty() && name.len() <= 80).then_some(name)
    };
    after("registry.npmjs.org/").or_else(|| after("No matching distribution found for ")).or_else(|| after("no matching package named "))
}

/// What the model reads when a command stopped at the protected terminal's wall.
pub(super) fn wall_note(kind: &str, output: &str) -> String {
    match kind {
        "install" => {
            let which = missing_library(output).map(|name| format!("«{name}» was not found")).unwrap_or_else(|| "That library was not found".to_string());
            format!("{which}: not in its official registry (check the name and the version), and, when the Mac has no network, not in the offline mirror either. Install the others without it (one name per command shows which are there; the read_skill tool with name offline-packages lists the mirror), do without that one, and say so in the delivery. Do not retry the same install.")
        }
        "network" => "This terminal reaches only the official package registries (pypi.org, registry.npmjs.org, crates.io, nodejs.org), through Earendel's proxy for pip, npm and cargo, and the loopback ports in $EARENDEL_TEST_PORTS (a server you start listens on 127.0.0.1 at one of them); any other host stays closed. Do not retry: use what is on this Mac or a library from those registries, and say so in the delivery.".to_string(),
        _ => "That is outside the project folder, and this terminal is closed there: nothing is read or written outside the project (not /tmp, not the home folder). Keep every file inside the project folder; temporary files go in $TMPDIR.".to_string(),
    }
}

/// What the model reads when a command in the protected terminal met one of its limits that is not
/// the folder or network wall, with what to do instead; None for any other failure.
pub fn terminal_limit_note(output: &str) -> Option<&'static str> {
    let lower = output.to_lowercase();
    // `ps` is setuid (no sandboxed process may start one); pgrep and pkill ask the system for every
    // process of the Mac, which the terminal does not give (audit 2026-11-29).
    if lower.contains("operation not permitted: ps") || lower.contains("sysmon request failed") || lower.contains("cannot get process list") {
        return Some("ps, pgrep and pkill do not work in this terminal: they need every process of the Mac. A command reaches its own processes: keep a pid with $! (or jobs and kill %1) and stop it with kill <pid>; lsof -p <pid> shows what it holds. Whatever a command leaves running is stopped when it ends.");
    }
    // Shared memory opens only by the names Python and joblib give it (sandbox terminal.rs
    // PROTECTED_IPC): a segment of another app could otherwise be read by its name.
    let refused = lower.contains("operation not permitted") || lower.contains("permissionerror") || lower.contains("eperm");
    if refused && (lower.contains("shm_open") || lower.contains("shared_memory") || lower.contains("sharedmemory")) {
        return Some("Shared memory here opens only under the names Python's multiprocessing.shared_memory (psm_…) and joblib (loky-…) give it: a segment by another name is refused, because one belonging to another app on this Mac could be read by its name. Semaphores work by any name. Use multiprocessing.shared_memory.SharedMemory without a name (or a name starting with psm_), pass the data through a pipe, a queue or a file in the project, or ask the person for the open terminal.");
    }
    None
}

/// The sentence the «Chiedi» card shows: why this command is asked. `again`: it already ran in the
/// protected terminal and stopped at the wall, so a yes runs it from the start.
pub(super) fn outside_why(kind: &str, again: bool) -> String {
    let what = match kind {
        "network" => tr("usa la rete"),
        "install" => tr("installa una libreria che non è tra quelle offline, quindi dalla rete"),
        _ => tr("legge o scrive fuori dalla cartella del progetto"),
    };
    if again {
        trf!("{}: nel terminale protetto si è fermato; con il tuo sì riparte da capo senza protezioni, solo questo comando", what)
    } else {
        trf!("{}: con il tuo sì gira senza protezioni, solo questo comando", what)
    }
}

/// What a call showed, kept short, returned with a later `repeated_call` of the same call.
pub(super) fn earlier_of(result: &Value) -> Value {
    let mut earlier = Map::new();
    for k in ["ok", "reason", "exit_code", "timed_out"] {
        if py::has(result, k) {
            earlier.insert(k.into(), result[k].clone());
        }
    }
    for k in ["stdout", "stderr"] {
        if py::truthy(get(result, k)) {
            earlier.insert(k.into(), s(&dt::excerpt(&py::str_or_empty(get(result, k)), 1200)));
        }
    }
    Value::Object(earlier)
}

/// The key of a command among the model's runs: the first file it names (main.py, index.html), else
/// the command itself, so a later run of the same program replaces the earlier one.
pub fn ran_key(command: &str) -> String {
    command.split_whitespace().map(|w| w.trim_matches(|c| c == '"' || c == '\'')).find(|w| {
        let lower = w.to_lowercase();
        [".py", ".js", ".mjs", ".html", ".htm", ".rs", ".sh", ".rb"].iter().any(|x| lower.ends_with(x)) && !w.starts_with('-')
    }).map(str::to_string).unwrap_or_else(|| text::head(command.trim(), 120).to_string())
}

/// One fact: what ran, by whom, its exit code and a short excerpt of what came out.
pub fn ran_entry(what: &str, row: &Value, by: &str) -> Value {
    let pick = |k: &str| text::strip(&py::str_or_empty(get(row, k))).to_string();
    let mut excerpt = [pick("stdout"), pick("stderr"), pick("detail"), pick("text"), pick("reason")].into_iter().find(|t| !t.is_empty()).unwrap_or_default();
    if let Some(errors) = get(row, "errors").as_array().filter(|e| !e.is_empty()) {
        excerpt = errors.iter().map(py::str_of).collect::<Vec<_>>().join("; ");
    }
    let excerpt: String = text::split_ws(&excerpt).join(" ");
    let mut entry = json!({"what": text::head(what, 160), "by": by, "ok": py::truthy(get(row, "ok")), "exit_code": get(row, "exit_code").clone(),
           "excerpt": text::head(&excerpt, 200)});
    if row["observations"].is_array() {
        entry["observations"] = row["observations"].clone();
    }
    entry
}

/// Reworks the end-of-job rule allows per job, and the shortest window for one (seconds).
pub const REWORKS_PER_JOB: i64 = 1;
pub const REWORK_MIN_WINDOW_S: f64 = 60.0;

/// What a request that keeps every source unchanged (developer_intent `source_readonly`) is told,
/// in the opening and when a file tool is refused.
pub const SOURCE_READONLY_REFUSAL: &str = "The request keeps every source of the project unchanged, byte for byte: write_file, apply_edit, notebook_edit, delete_file and delegate are not used, and a command that changes a source is named at finish. Read the files, run checks and commands, and report what you found in finish's summary.";

/// A data migration on the tool loop (the plan engine frames the same host contract,
/// `jobs_sqlite_migration_spec.txt`; this one has no static review).
pub const SQLITE_MIGRATION_NOTE: &str = "The person selected a copy of a SQLite database for this request; its current schema is in selected_data below. Write migration.sql as complete SQL statements ending in semicolons: the host opens the copy, owns BEGIN/COMMIT/ROLLBACK, raises user_version once and runs the SQL on a staged copy. Never write transactions, savepoints, PRAGMA, ATTACH/DETACH, extensions, triggers, virtual tables or temporary schemas; preserve existing rows and identifiers. SQLite cannot add a NOT NULL column without a default to populated rows: rebuild the table and copy its rows instead. finish runs the mandatory check sqlite_migrate migration.sql on a staged copy and returns SQLite's error if it fails; only a migration that ran on the final sources is promoted, after the delivery. The program's own tests cannot read the database copy. Limits: 8 MiB database, 128 KiB SQL, 64 statements, 30 seconds.";

/// path -> sha256 of a listing's rows.
pub(super) fn file_hashes(rows: &Value) -> BTreeMap<String, String> {
    py::list(rows)
        .iter()
        .filter_map(|row| Some((row["path"].as_str()?.to_string(), py::str_of(get(row, "sha256")))))
        .collect()
}
