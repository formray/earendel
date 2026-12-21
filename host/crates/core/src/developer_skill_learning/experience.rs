//! Learn a repair sequence across independent native jobs. The only vocabulary
//! crossing the project boundary is defined here. No model, source or log text
//! is used to write the guide. It stays outside the skill index until reviewed.
use super::*;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::os::unix::fs::OpenOptionsExt;

struct Pattern {
    name: &'static str,
    profile: &'static str,
    diagnostic: &'static str,
    focus: &'static str,
}

const PATTERNS: &[Pattern] = &[
    Pattern { name: "repair-python-syntax", profile: "python_check", diagnostic: "syntax error",
        focus: "Inspect the flagged statement and the preceding logical line for unmatched delimiters, missing colons and incomplete expressions." },
    Pattern { name: "repair-python-indentation", profile: "python_check", diagnostic: "indentation error",
        focus: "Compare the block header and adjacent statements at the same nesting level. Check the leading whitespace before changing the block." },
    Pattern { name: "repair-node-syntax", profile: "node_check", diagnostic: "syntax error",
        focus: "Inspect the enclosing expression for unmatched braces, delimiters or template strings. Check the project's module mode before changing imports." },
    Pattern { name: "repair-shell-blocks", profile: "shell_check", diagnostic: "unexpected end of file",
        focus: "Match each open shell construct to its closing keyword or brace. Check any here-document terminator before adding a missing closer." },
    Pattern { name: "repair-shell-quotes", profile: "shell_check", diagnostic: "unmatched delimiter",
        focus: "Trace quoting and command substitutions from the indicated line. Check which delimiters the shell treats as literal before changing the text." },
    Pattern { name: "repair-shell-syntax", profile: "shell_check", diagnostic: "unexpected token",
        focus: "Inspect the token and the preceding command separator. Check the script's interpreter and the surrounding control structure." },
    Pattern { name: "repair-rust-borrows", profile: "rust_build", diagnostic: "error[E0502]: conflicting borrows",
        focus: "Trace the last use of the shared borrow. Check whether it can end before the mutation without changing the order of effects." },
    Pattern { name: "repair-rust-mutable-borrows", profile: "rust_build", diagnostic: "error[E0499]: multiple mutable borrows",
        focus: "Compare the two mutable borrow spans. Check whether the first borrow can end before the next one starts." },
    Pattern { name: "repair-rust-move", profile: "rust_build", diagnostic: "error[E0382]: use after move",
        focus: "Find the first ownership transfer and the later use. Check whether the first consumer can borrow the value before considering a clone." },
    Pattern { name: "repair-rust-types", profile: "rust_build", diagnostic: "error[E0308]: mismatched",
        focus: "Compare expected and actual types at the boundary. Follow the value to its producer and check the intended type before adding a conversion." },
    Pattern { name: "repair-rust-trait", profile: "rust_build", diagnostic: "error[E0277]: trait bound",
        focus: "Locate the required bound and the concrete type at the call site. Check the intended implementation before changing a public bound." },
];

// A parser may echo source text or follow an unmatched quote with a
// secondary end-of-file diagnostic. Trust only the first diagnostic, from
// stderr, attributed to the exact script that the built-in profile checked.
pub(super) fn shell_diagnostic(row: &Value) -> Option<&'static str> {
    let path = row["path"].as_str()?;
    if ![".sh", ".bash", ".zsh"].iter().any(|s| path.ends_with(s)) {
        return None;
    }
    let first = row["stderr"].as_str()?.lines().find(|line| !line.trim().is_empty())?;
    let rest = first.strip_prefix(path)?.strip_prefix(':')?;
    let (position, message) = rest.split_once(": ")?;
    let (line, bash) = match position.strip_prefix(" line ") {
        Some(n) => (n, true),
        None => (position, false),
    };
    if line.parse::<u32>().ok()? == 0 {
        return None;
    }
    match (bash, message) {
        (true, "syntax error: unexpected end of file") => Some("unexpected end of file"),
        (true, s) if s.starts_with("unexpected EOF while looking for matching ") => Some("unmatched delimiter"),
        (false, s) if s.starts_with("unmatched ") => Some("unmatched delimiter"),
        (true, s) if s.starts_with("syntax error near unexpected token ") => Some("unexpected token"),
        (false, s) if s.starts_with("parse error near ") => Some("unexpected token"),
        _ => None,
    }
}

#[derive(Default)]
struct Attempt {
    step: u64,
    inspected: bool,
    edited: bool,
    targeted: bool,
    passed: bool,
    invalid: bool,
}

// Count at most one observation per diagnostic and job. A failed or stale
// recheck wins over another success in that job. Never correlate by basename.
fn observe_pattern(p: &Pattern, rows: &[Value], delivered: bool) -> Option<Attempt> {
    let mut files = BTreeMap::<&str, Attempt>::new();
    for (i, row) in rows.iter().enumerate() {
        let target = if row["phase"] == "check" && row["profile"] == "python_check"
            && row["path"] == "" && row["ok"] == true {
            &row["checked_source"]
        } else {
            &row["path"]
        };
        let Some(path) = target.as_str().filter(|s| !s.is_empty()) else {
            continue;
        };
        let Some(step) = row["step"].as_u64() else {
            continue;
        };
        if row["phase"] == "check" && row["profile"] == p.profile && row["origin"] != "previous" {
            let ran = (matches!(
                row["origin"].as_str(),
                Some("actor" | "finish" | "combined")
            ) || rows.get(i + 1).is_some_and(|r| inspection(row, r))) && row["timed_out"] != true
                && row["cancelled"] != true
                && row["unobserved"] != true;
            if let Some(a) = files.get_mut(path) {
                if a.edited {
                    a.passed = ran
                        && row["ok"] == true
                        && row["exit_code"] == 0
                        && row["reason"].is_null()
                        && step >= a.step;
                    a.invalid |= !a.passed;
                    a.step = step;
                    continue;
                }
                files.remove(path);
            }
            if ran
                && row["ok"] == false
                && row["exit_code"].as_i64().is_some_and(|c| c > 0)
                && diagnostic(row) == p.diagnostic
            {
                files.insert(
                    path,
                    Attempt {
                        step,
                        targeted: true,
                        ..Attempt::default()
                    },
                );
            }
        } else if row["phase"] == "tool" && row["ok"] == true {
            let Some(a) = files.get_mut(path) else {
                continue;
            };
            match row["tool"].as_str() {
                Some("read_file") if !a.edited && step >= a.step => a.inspected = true,
                Some("delete_file") => a.invalid = true,
                Some("apply_edit") if row["changed"] == false => (),
                Some("write_file") if row["changed"] != true => (),
                Some("apply_edit" | "write_file") => {
                    a.invalid |= step < a.step;
                    a.step = step;
                    a.edited = true;
                    a.passed = false;
                    a.targeted &= row["tool"] == "apply_edit";
                }
                _ => (),
            }
        }
    }
    let mut observations = files.into_values().filter(|a| a.edited);
    let mut result = observations.next()?;
    result.invalid |= !delivered || !result.passed;
    for a in observations {
        result.invalid |= a.invalid || !a.passed;
        result.inspected &= a.inspected;
        result.targeted &= a.targeted;
    }
    Some(result)
}

#[derive(Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Evidence {
    seen: Vec<String>,
    projects: BTreeSet<String>,
    inspected: bool,
    targeted: bool,
    setbacks: u32,
    closed: bool,
}

type State = BTreeMap<String, Evidence>;
const FILE: &str = "experience.json";
const WINDOW: usize = 128;
fn hash(s: &str) -> String {
    text::sha256_hex(s.as_bytes())
}

fn load(ctx: &Ctx) -> PyResult<State> {
    let dir = base(ctx)?;
    let path = dir.join(FILE);
    guard(&path)?;
    if is_symlink(&dir) {
        return Err(PyErr::value("invalid experience directory"));
    }
    match path.symlink_metadata() {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(State::new()),
        Ok(m) if m.is_file() && m.len() <= 256 * 1024 => {
            let state: State = serde_json::from_str(&read_text(&path)?)
                .map_err(|_| PyErr::value("invalid experience data"))?;
            // Only our finite vocabulary and bounded digests may be re-saved.
            for (name, e) in &state {
                if !PATTERNS.iter().any(|p| p.name == name)
                    || e.seen.len() > WINDOW
                    || e.projects.len() > e.seen.len()
                    || e.seen
                        .iter()
                        .chain(&e.projects)
                        .any(|s| s.len() != 64 || !s.bytes().all(|b| b.is_ascii_hexdigit()))
                {
                    return Err(PyErr::value("invalid evidence"));
                }
            }
            Ok(state)
        }
        _ => Err(PyErr::value("invalid experience file")),
    }
}

fn save(ctx: &Ctx, state: &State) -> PyResult<()> {
    let path = folder(ctx, ".")?.join(FILE);
    persist(&path, &json!(state).to_string(), true)
}

// A completed Markdown file is the only signal the normal skill loader needs.
// Publish it last, without ever replacing a concurrent file or following a link.
fn persist(path: &Path, contents: &str, replace: bool) -> PyResult<()> {
    guard(path)?;
    let tmp = path.with_extension(format!("{}.tmp", std::process::id()));
    let mut f = fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .mode(0o600)
        .open(&tmp)
        .map_err(|e| os_error(&e, &tmp))?;
    let result = f.write_all(contents.as_bytes()).and_then(|_| {
        if replace {
            fs::rename(&tmp, path)
        } else {
            fs::hard_link(&tmp, path)
        }
    });
    if !replace || result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result.map_err(|e| os_error(&e, path))
}

pub fn observe(
    ctx: &Ctx,
    project: &str,
    job: &str,
    rows: &[Value],
    delivered: bool,
) -> PyResult<()> {
    if project.is_empty() || job.is_empty() || !enabled(ctx)? {
        return Ok(());
    }
    let observations: Vec<_> = PATTERNS
        .iter()
        .filter_map(|p| observe_pattern(p, rows, delivered).map(|a| (p, a)))
        .collect();
    if observations.is_empty() {
        return Ok(());
    }
    let _guard = revisions::lock();
    let mut state = load(ctx)?;
    let mut changed = false;
    let id = hash(job);
    for (p, a) in observations {
        let e = state.entry(p.name.into()).or_default();
        if e.closed || e.seen.contains(&id) {
            continue;
        }
        changed = true;
        if e.seen.len() >= WINDOW {
            e.seen.remove(0);
        }
        e.seen.push(id.clone());
        if a.invalid {
            e.projects.clear();
            e.setbacks = e.setbacks.saturating_add(1);
        } else {
            e.inspected = (e.projects.is_empty() || e.inspected) && a.inspected;
            e.targeted = (e.projects.is_empty() || e.targeted) && a.targeted;
            if e.projects.len() < WINDOW {
                e.projects.insert(hash(project));
            }
        }
    }
    if changed {
        save(ctx, &state)?
    }
    Ok(())
}

fn render(p: &Pattern, inspected: bool, targeted: bool) -> (String, String) {
    let inspect = if inspected {
        "Use read_file on the failing target before editing. "
    } else {
        ""
    };
    let edit = if targeted {
        "Use apply_edit with enough unchanged context to isolate one occurrence."
    } else {
        "Change only the relevant code and preserve unrelated edits."
    };
    let description = format!(
        "Recheck a {} failure reporting {}.",
        p.profile, p.diagnostic
    );
    let body = format!(
        "When {} reports {}:\n1. {inspect}{}\n2. {edit}\n3. Run {} again on the same path. \
         If it still fails, inspect the new diagnostic before making another change. \
         A passing check covers only this target. Test the requested behavior separately.",
        p.profile, p.diagnostic, p.focus, p.profile
    );
    (description, body)
}

/// A closed-vocabulary lookup key. Never carry compiler output, paths or prompts.
pub struct Match(&'static Pattern, bool);

fn inspection(row: &Value, read: &Value) -> bool {
    row["phase"] == "check" && row["origin"] == "inspection"
        && row["profile"] == "python_check" && row["ok"] == false
        && read["phase"] == "tool" && read["tool"] == "read_file" && read["ok"] == true
        && row["path"] == read["path"] && row["step"] == read["step"]
}

/// Only a real failed check from the latest exchange can trigger retrieval.
/// A batch may inspect files after the check. Cross only successful passive
/// reads in this same step. A command, write, recovery, refusal, later check
/// or unknown operation supersedes the earlier evidence.
pub fn matching_check(history: &[Value], step: i64) -> Option<Match> {
    let mut recent = history.iter().enumerate().rev();
    let (index, tool) = recent.find(|(i, r)| {
        if *i > 0 && inspection(&history[*i - 1], r) {
            return true;
        }
        let passive = r["phase"] == "skill_read"
            || (r["phase"] == "tool"
                && r["ok"] == true
                && matches!(
                    r["tool"].as_str(),
                    Some(
                        "read_file"
                            | "list_files"
                            | "search_files"
                            | "find_tools"
                            | "read_skill"
                            | "query_table"
                            | "view_image"
                    )
                ));
        r["step"] != step || !passive
    })?;
    let on_read = index > 0 && inspection(&history[index - 1], tool);
    if tool["phase"] != "tool" || tool["step"] != step || (!on_read && tool["ok"] != false) {
        return None;
    }
    let origin = match tool["tool"].as_str()? {
        "read_file" if on_read => "inspection",
        "run_check" => "actor",
        "finish" if tool["stage"] == "mandatory_checks" => "finish",
        _ => return None,
    };
    // A rejected finish records the rework request between the real check
    // and its tool result. It carries no new check or project change.
    let mut row = recent.next()?.1;
    if origin == "finish"
        && row["phase"] == "rework_requested"
        && row["stage"] == "mandatory_checks"
        && row["step"] == step
    {
        row = recent.next()?.1;
    }
    if row["phase"] != "check"
        || row["origin"] != origin
        || row["step"] != step
        || row["ok"] != false
        || row["exit_code"].as_i64()? <= 0
        || row["timed_out"] == true
        || row["cancelled"] == true
        || row["unobserved"] == true
        || row["path"].as_str()?.is_empty()
    {
        return None;
    }
    let category = diagnostic(row);
    let p = PATTERNS
        .iter()
        .find(|p| row["profile"] == p.profile && category == p.diagnostic)?;
    if history.iter().any(|r| {
        r["phase"] == "experience_guide" || (r["phase"] == "skill_read" && r["name"] == p.name)
    }) {
        return None;
    }
    Some(Match(p, on_read))
}

impl Match {
    pub fn on_read(&self) -> bool {
        self.1
    }

    pub fn name(&self) -> &'static str {
        self.0.name
    }
    pub fn profile(&self) -> &'static str {
        self.0.profile
    }

    /// Re-open the active pair at generation time. The sidecar alone does not
    /// authorize arbitrary Markdown. Only the exact short template the person
    /// could have reviewed is eligible, including approvals before retrieval.
    pub fn approved(&self, ctx: &Ctx) -> Option<String> {
        let _guard = revisions::lock();
        if !enabled(ctx).ok()? {
            return None;
        }
        let p = self.0;
        let root = base(ctx).ok()?;
        let dir = root.join("promoted");
        let file = format!("{}.md", p.name);
        if is_symlink(&root)
            || is_symlink(&dir)
            || ctx.skills_dir.join(&file).symlink_metadata().is_ok()
        {
            return None;
        }
        let path = dir.join(file);
        let sidecar = path.with_extension("json");
        for file in [&path, &sidecar] {
            guard(file).ok()?;
            let metadata = file.symlink_metadata().ok()?;
            if !metadata.is_file() || metadata.len() > 2048 {
                return None;
            }
        }
        let meta: Value = serde_json::from_str(&read_text(&sidecar).ok()?).ok()?;
        if meta["origin"] != "experience"
            || meta["confirmed_by"] != "person"
            || meta["action"] != "create"
            || meta["status"] != "learned"
            || !meta["source"].is_null()
            || !meta["job"].is_null()
            || meta["projects"].as_u64()? < 2
        {
            return None;
        }
        let approved = read_text(&path).ok()?;
        for (inspected, targeted) in [(true, true), (false, true), (true, false), (false, false)] {
            let (description, body) = render(p, inspected, targeted);
            let text = skill_text(&description, &body);
            if text == approved {
                return Some(text);
            }
        }
        None
    }
}

fn draft(ctx: &Ctx, p: &Pattern, e: &Evidence) -> PyResult<Option<Value>> {
    if e.closed || e.projects.len() < 2 {
        return Ok(None);
    }
    let base = base(ctx)?;
    for dir in [
        ctx.skills_dir.clone(),
        base.join("candidates"),
        base.join("archived"),
        base.join("promoted"),
    ] {
        if is_symlink(&dir)
            || ["md", "json"].iter().any(|ext| {
                dir.join(format!("{}.{ext}", p.name))
                    .symlink_metadata()
                    .is_ok()
            })
        {
            return Ok(None);
        }
    }
    let (description, body) = render(p, e.inspected, e.targeted);
    let raw = json!({"name":p.name,"description":description,"action":"create","body":body});
    let empty = Py::List(vec![]);
    let (skill, _) = validate(
        ctx,
        &Py::from_value(&raw)?,
        &empty,
        &empty,
        &empty,
        None,
        &mut bench_from(ctx),
    )?;
    let Some(skill) = skill else { return Ok(None) };
    let token = hash(&json!([raw, e]).to_string());
    Ok(Some(
        json!({"name":skill.name,"description":skill.description,"body":skill.body,"projects":e.projects.len(),"setbacks":e.setbacks,"token":token}),
    ))
}

pub fn drafts(ctx: &Ctx) -> PyResult<Vec<Value>> {
    let _guard = revisions::lock();
    if !enabled(ctx)? {
        return Ok(vec![]);
    }
    let state = load(ctx)?;
    let mut out = vec![];
    for p in PATTERNS {
        if let Some(e) = state.get(p.name) {
            if let Some(d) = draft(ctx, p, e)? {
                out.push(d);
            }
        }
    }
    Ok(out)
}

// The client can return only the token for a specific reviewed snapshot.
pub fn decide(ctx: &Ctx, token: &str, approve: bool) -> PyResult<bool> {
    let _guard = revisions::lock();
    if !enabled(ctx)? {
        return Ok(false);
    }
    let mut state = load(ctx)?;
    for p in PATTERNS {
        let Some(e) = state.get_mut(p.name) else {
            continue;
        };
        let Some(d) = draft(ctx, p, e)? else { continue };
        if d["token"] != token {
            continue;
        }
        if approve {
            let dir = folder(ctx, "promoted")?;
            let meta = json!({"created":ctx.today,"action":"create","job":null,"origin":"experience","status":"learned","confirmed_by":"person","projects":e.projects.len(),"setbacks":e.setbacks});
            let sidecar = dir.join(format!("{}.json", p.name));
            let body = skill_text(
                d["description"].as_str().unwrap(),
                d["body"].as_str().unwrap(),
            );
            persist(&sidecar, &meta.to_string(), false)?;
            persist(&dir.join(format!("{}.md", p.name)), &body, false).inspect_err(|_| {
                let _ = fs::remove_file(sidecar);
            })?;
        }
        *e = Evidence {
            closed: true,
            ..Evidence::default()
        };
        save(ctx, &state)?;
        return Ok(true);
    }
    Ok(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shell_experience_matches_only_diagnostics_of_the_checked_script() {
        let candidate = |path: &str, profile: &str, stderr: &str, stdout: &str| {
            let rows = [
                json!({"step":1,"phase":"check","origin":"actor","profile":profile,
                    "path":path,"ok":false,"exit_code":1,"stderr":stderr,"stdout":stdout}),
                json!({"step":1,"phase":"tool","tool":"run_check","ok":false}),
            ];
            matching_check(&rows, 1).map(|p| p.name())
        };
        let block = "lib/job.sh: line 5: syntax error: unexpected end of file";
        let quote = "lib/job.sh: line 4: unexpected EOF while looking for matching `\"'\n";
        let token = "lib/job.sh: line 2: syntax error near unexpected token `fi'";
        for (stderr, guide) in [
            (block, "repair-shell-blocks"),
            (&format!("{quote}{block}")[..], "repair-shell-quotes"),
            (token, "repair-shell-syntax"),
            ("lib/job.sh:3: unmatched '", "repair-shell-quotes"),
            ("lib/job.sh:3: parse error near `fi'", "repair-shell-syntax"),
        ] {
            assert_eq!(candidate("lib/job.sh", "shell_check", stderr, ""), Some(guide));
        }
        for (path, profile, stderr, stdout) in [
            ("job.sh", "shell_check", block, ""),
            ("", "shell_check", block, ""),
            ("lib/job.sh", "shell_check", "", block),
            ("lib/job.sh", "shell_test", block, ""),
            ("lib/job.sh", "shell_check", "lib/job.sh: line 0: syntax error: unexpected end of file", ""),
            ("lib/job.sh", "shell_check", "lib/job.sh: line 5: arbitrary error\nlib/job.sh: line 5: syntax error: unexpected end of file", ""),
            ("lib/job.sh", "shell_check", "lib/job.sh:5:4: error: SC1010", ""),
            ("lib/job.sh", "shell_check", "lib/job.sh: line 3: cannot open file", ""),
        ] {
            assert_eq!(candidate(path, profile, stderr, stdout), None, "{stderr}");
        }
    }

    fn repair() -> Vec<Value> {
        vec![
            json!({"step":1,"phase":"check","origin":"actor","profile":"python_check","path":"src/a","exit_code":1,"ok":false,"stderr":"SyntaxError: bad"}),
            json!({"step":2,"phase":"tool","tool":"apply_edit","path":"src/a","ok":true}),
            json!({"step":3,"phase":"check","origin":"finish","profile":"python_check","path":"src/a","exit_code":0,"ok":true}),
        ]
    }

    #[test]
    fn reading_an_original_source_needs_a_matching_compiler_failure_and_scoped_recheck() {
        let mut rows = repair();
        rows[0]["origin"] = json!("inspection");
        rows.insert(1, json!({"phase":"tool","tool":"read_file","path":"src/a","step":1,"ok":true}));
        rows[3]["path"] = json!("");
        rows[3]["checked_source"] = json!("src/a");
        assert_eq!(matching_check(&rows[..2], 1).map(|p| p.name()), Some("repair-python-syntax"));
        let result = observe_pattern(&PATTERNS[0], &rows, true).unwrap();
        assert!(result.inspected && !result.invalid);
        for (field, value) in [("tool", json!("run_command")), ("ok", json!(false)),
                               ("path", json!("other")), ("step", json!(2))] {
            let mut unrelated = rows.clone();
            unrelated[1][field] = value;
            assert!(matching_check(&unrelated[..2], 1).is_none());
            assert!(observe_pattern(&PATTERNS[0], &unrelated, true).is_none());
        }
        for other in [Value::Null, json!("elsewhere/a")] {
            rows[3]["checked_source"] = other;
            assert!(observe_pattern(&PATTERNS[0], &rows, true).unwrap().invalid);
        }
    }

    #[test]
    fn python_experience_uses_only_the_parser_verdict() {
        let mut rows = repair();
        for (stderr, stdout, guide) in [
            ("  File \"src/a\", line 8\n    SyntaxError: fake\n    ^\nIndentationError: unexpected indent\n", "", Some("repair-python-indentation")),
            ("TabError: inconsistent use of tabs and spaces in indentation", "", Some("repair-python-indentation")),
            ("OSError: unavailable", "SyntaxError: not a parser error", None),
            ("    SyntaxError: source excerpt\nUnicodeDecodeError: invalid byte", "", None),
            ("SyntaxError: invalid syntax\n", "", Some("repair-python-syntax")),
        ] {
            rows[0]["stderr"] = json!(stderr);
            rows[0]["stdout"] = json!(stdout);
            let failure = [rows[0].clone(), json!({"step":1,"phase":"tool","tool":"run_check","ok":false})];
            assert_eq!(matching_check(&failure, 1).map(|p| p.name()), guide);
            for p in &PATTERNS[..2] {
                assert_eq!(observe_pattern(p, &rows, true).is_some(), guide == Some(p.name));
            }
        }
    }

    #[test]
    fn same_turn_inspection_keeps_the_latest_failed_check_until_superseded() {
        let mut rows = vec![
            repair()[0].clone(),
            json!({"step":1,"phase":"tool","tool":"run_check","path":"src/a","ok":false}),
            json!({"step":1,"phase":"tool","tool":"read_file","path":"src/a","ok":true}),
        ];
        assert_eq!(
            matching_check(&rows, 1).map(|h| h.name()),
            Some("repair-python-syntax")
        );
        rows.push(json!({"step":1,"phase":"tool","tool":"list_files","ok":true}));
        rows.push(json!({"step":1,"phase":"tool","tool":"search_files","ok":true}));
        assert!(matching_check(&rows, 1).is_some());
        assert!(matching_check(&rows, 2).is_none());
        for after in [
            json!({"step":1,"phase":"tool","tool":"write_file","path":"src/b","ok":true,"changed":true}),
            json!({"step":1,"phase":"tool","tool":"apply_edit","path":"src/a","ok":true}),
            json!({"step":1,"phase":"tool","tool":"delete_file","ok":true}),
            json!({"step":1,"phase":"tool","tool":"run_command","ok":true}),
            json!({"step":1,"phase":"tool","tool":"run_check","ok":false,"reason":"repeated_call"}),
            json!({"step":1,"phase":"tool","tool":"unknown","ok":true}),
            json!({"step":1,"phase":"check","origin":"actor","profile":"python_check","path":"src/a","ok":true,"exit_code":0}),
            json!({"step":1,"phase":"skill_read","name":"repair-python-syntax"}),
            json!({"step":1,"phase":"recovery"}),
            json!({"step":2,"phase":"tool","tool":"read_file","ok":true}),
        ] {
            let mut observed = rows.clone();
            observed.push(after);
            observed.push(json!({"step":1,"phase":"tool","tool":"read_file","ok":true}));
            assert!(matching_check(&observed, 1).is_none(), "{observed:?}");
        }
        let mut next = rows[0].clone();
        next["stderr"] = json!("IndentationError: different failure");
        rows.push(next);
        rows.push(rows[1].clone());
        rows.push(rows[2].clone());
        assert_eq!(
            matching_check(&rows, 1).map(|h| h.name()),
            Some("repair-python-indentation")
        );
    }

    #[test]
    fn only_a_matching_current_diagnostic_can_offer_one_still_approved_guide() {
        let dir = super::super::tests::tmp("experience-use");
        let mut ctx = super::super::tests::ctx(&dir);
        ctx.module_dir = dir.join("scripts");
        ctx.skills_dir = ctx.module_dir.join("developer-skills");
        let rows = repair();
        for project in ["one", "two"] {
            observe(&ctx, project, project, &rows, true).unwrap();
        }
        let draft = drafts(&ctx).unwrap().pop().unwrap();
        let event = rows[0].clone();
        let candidates = vec![
            event.clone(),
            json!({"phase":"tool","tool":"run_check","step":1,"ok":false}),
        ];
        let hint = matching_check(&candidates, 1).unwrap();
        assert!(hint.approved(&ctx).is_none());
        assert!(decide(&ctx, draft["token"].as_str().unwrap(), true).unwrap());
        assert!(hint
            .approved(&ctx)
            .unwrap()
            .contains(draft["body"].as_str().unwrap()));
        assert!(matching_check(&candidates, 2).is_none());
        for (k, v) in [
            ("origin", json!("previous")),
            ("exit_code", json!(0)),
            ("timed_out", json!(true)),
            ("cancelled", json!(true)),
            ("unobserved", json!(true)),
            ("profile", json!("python_test")),
            ("stderr", json!("UnknownError: data")),
            ("path", json!("")),
        ] {
            let mut rows = candidates.clone();
            rows[0][k] = v;
            assert!(matching_check(&rows, 1).is_none(), "{rows:?}");
        }
        let mut other = candidates.clone();
        other[0]["stderr"] = json!("IndentationError: bad");
        assert!(matching_check(&other, 1).unwrap().approved(&ctx).is_none());
        for prior in [
            json!({"phase":"skill_read","name":hint.name()}),
            json!({"phase":"experience_guide","name":"other"}),
        ] {
            let mut rows = candidates.clone();
            rows.insert(0, prior);
            assert!(matching_check(&rows, 1).is_none());
        }
        let mut finished = candidates.clone();
        finished[0]["origin"] = json!("finish");
        finished[1] =
            json!({"phase":"tool","tool":"finish","stage":"mandatory_checks","ok":false,"step":1});
        assert!(matching_check(&finished, 1).is_some());
        finished.insert(
            1,
            json!({"phase":"rework_requested","stage":"mandatory_checks","step":1}),
        );
        assert!(matching_check(&finished, 1).is_some());
        let mut changed = candidates.clone();
        changed.push(json!({"phase":"tool","tool":"apply_edit","ok":true,"step":1}));
        assert!(matching_check(&changed, 1).is_none());
        ctx.switch = "0".into();
        assert!(hint.approved(&ctx).is_none());
        ctx.switch.clear();
        assert!(archive(&ctx, hint.name()).unwrap());
        assert!(hint.approved(&ctx).is_none());
        assert!(restore(&ctx, hint.name()).unwrap());
        let text = hint.approved(&ctx).unwrap();
        let md = base(&ctx)
            .unwrap()
            .join("promoted")
            .join(format!("{}.md", hint.name()));
        fs::write(&md, format!("{text}private additions")).unwrap();
        assert!(hint.approved(&ctx).is_none());
        fs::write(&md, text).unwrap();
        let sidecar = md.with_extension("json");
        let mut meta: Value = serde_json::from_str(&fs::read_to_string(&sidecar).unwrap()).unwrap();
        for (k, v) in [
            ("source", json!("document")),
            ("origin", json!("job")),
            ("status", json!("archived")),
            ("confirmed_by", json!("model")),
        ] {
            let old = std::mem::replace(&mut meta[k], v);
            fs::write(&sidecar, meta.to_string()).unwrap();
            assert!(hint.approved(&ctx).is_none());
            meta[k] = old;
        }
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn stored_text_cannot_supply_a_guide_or_overwrite_an_existing_file() {
        let dir = super::super::tests::tmp("experience-state");
        let ctx = super::super::tests::ctx(&dir);
        let path = folder(&ctx, ".").unwrap().join(FILE);
        fs::write(&path, r#"{"repair-python-syntax":{"seen":["one","two"],"projects":["alpha","beta"],"inspected":true,"targeted":true,"setbacks":0,"closed":false}}"#).unwrap();
        assert!(drafts(&ctx).is_err());
        assert!(persist(&path, "overwrite", false).is_err());
        assert!(fs::read_to_string(&path).unwrap().contains("alpha"));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn only_a_current_success_after_a_real_edit_of_that_target_counts() {
        let eligible = |rows: &[Value], delivered| {
            observe_pattern(&PATTERNS[0], rows, delivered).is_some_and(|a| !a.invalid)
        };
        let rows = repair();
        assert!(eligible(&rows, true));
        assert!(!eligible(&rows, false));
        for (i, key, value) in [
            (0, "origin", json!("previous")),
            (0, "exit_code", json!(0)),
            (0, "timed_out", json!(true)),
            (0, "stderr", json!("ValueError: unexpected")),
            (1, "changed", json!(false)),
            (1, "ok", json!(false)),
            (1, "path", json!("other/a")),
            (1, "tool", json!("write_file")),
            (2, "origin", json!("previous")),
            (2, "cancelled", json!(true)),
            (2, "unobserved", json!(true)),
            (2, "reason", json!("no_tests_executed")),
            (2, "exit_code", json!(1)),
            (2, "step", json!(1)),
            (2, "path", json!("a")),
            (2, "profile", json!("python_test")),
        ] {
            let mut rows = repair();
            rows[i][key] = value;
            assert!(!eligible(&rows, true), "{rows:?}");
        }
        let mut rows = repair();
        rows.push(json!({"step":4,"phase":"tool","tool":"write_file","path":"src/a","ok":true,"changed":true}));
        assert!(!eligible(&rows, true));
        rows.push(json!({"step":5,"phase":"check","origin":"finish","profile":"python_check","path":"src/a","exit_code":0,"ok":true}));
        let a = observe_pattern(&PATTERNS[0], &rows, true).unwrap();
        assert!(!a.invalid && !a.targeted);
        rows.push(json!({"step":6,"phase":"tool","tool":"delete_file","path":"src/a","ok":true}));
        assert!(!eligible(&rows, true));
    }

    #[test]
    fn observed_steps_are_intersected_and_collisions_and_disabled_learning_block_approval() {
        use std::os::unix::fs::PermissionsExt;
        let dir = super::super::tests::tmp("experience");
        let mut ctx = super::super::tests::ctx(&dir);
        ctx.module_dir = dir.join("scripts");
        ctx.skills_dir = ctx.module_dir.join("developer-skills");
        let mut rows = repair();
        rows.insert(
            1,
            json!({"step":1,"phase":"tool","tool":"read_file","path":"src/a","ok":true}),
        );
        let path = base(&ctx).unwrap().join(FILE);
        ctx.switch = "0".into();
        observe(&ctx, "one", "first", &rows, true).unwrap();
        assert!(!path.exists());
        ctx.switch.clear();
        observe(&ctx, "one", "first", &rows, true).unwrap();
        assert_eq!(
            fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o600
        );
        observe(&ctx, "two", "second", &repair(), true).unwrap();
        let initial = drafts(&ctx).unwrap().pop().unwrap();
        assert!(!initial["body"].as_str().unwrap().contains("read_file"));
        assert!(initial["body"].as_str().unwrap().contains("apply_edit"));
        let token = initial["token"].as_str().unwrap();
        ctx.switch = "0".into();
        assert!(drafts(&ctx).unwrap().is_empty());
        assert!(!decide(&ctx, token, true).unwrap());
        ctx.switch.clear();
        rows[2]["tool"] = json!("write_file");
        rows[2]["changed"] = json!(true);
        observe(&ctx, "three", "third", &rows, true).unwrap();
        assert!(!decide(&ctx, token, true).unwrap());
        let next = drafts(&ctx).unwrap().pop().unwrap();
        assert!(!next["body"].as_str().unwrap().contains("apply_edit"));
        let candidate = folder(&ctx, "candidates")
            .unwrap()
            .join("repair-python-syntax.md");
        fs::write(&candidate, "existing document guide").unwrap();
        assert!(!decide(&ctx, next["token"].as_str().unwrap(), true).unwrap());
        assert!(drafts(&ctx).unwrap().is_empty());
        assert_eq!(
            fs::read_to_string(candidate).unwrap(),
            "existing document guide"
        );
        fs::remove_dir_all(dir).unwrap();
    }
}
