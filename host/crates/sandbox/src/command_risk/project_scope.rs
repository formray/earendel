//! Catch accidental excursions in a generated command before any part of
//! the line runs. This is a lexical check, not an access-control boundary.
//! Never resolve a candidate on disk, expand a glob or consult another home.
//! Dynamic code, links and programs started by the line can do more than the
//! words here describe. Interactive terminals do not use this preflight.

use super::{base, is_assignment, split_script, substitutions, PREFIXES};
use std::path::{Component, Path};

/// The shell starts in the project root. Packages can start tests below it.
pub fn outside_project(script: &str, root: &Path) -> bool {
    outside_project_at(script, root, 0)
}

pub(crate) fn outside_project_at(script: &str, root: &Path, depth: usize) -> bool {
    check(script, root, depth, 0)
}

fn check(script: &str, root: &Path, mut depth: usize, nesting: usize) -> bool {
    // Limit nested shells and substitutions, including malformed model text.
    if nesting > 8 {
        return true;
    }
    if let Some(inner) = substitutions(script) {
        if inner.iter().any(|s| check(s, root, depth, nesting + 1)) {
            return true;
        }
    }
    let mut previous = None;
    for (words, _) in split_script(script, true) {
        if words.is_empty() {
            depth = 0;
            previous = None;
            continue;
        }
        let start = words
            .iter()
            .position(|w| !is_assignment(w) && !PREFIXES.contains(&base(w)));
        let program = start.map(|i| base(&words[i])).unwrap_or("");
        let args = start.map(|i| &words[i + 1..]).unwrap_or_default();
        let change = matches!(program, "cd" | "pushd");
        let cleanup = matches!(program, "rm" | "rmdir" | "unlink" | "mv" | "trash")
            || (program == "find" && args.iter().any(|w| w == "-delete"));
        let lookup = matches!(program, "find" | "ls" | "du" | "tree" | "mdfind" | "fd" | "rg");
        let mut next_depth = depth;
        if change {
            let Some(target) = args
                .iter()
                .take_while(|arg| !matches!(arg.as_str(), "<" | ">"))
                .find(|arg| !matches!(arg.as_str(), "--" | "-P" | "-L"))
            else {
                return true; // bare cd goes home
            };
            let target_depth = if target == "-" {
                previous
            } else {
                local_depth(target, root, depth)
            };
            let Some(next) = target_depth else { return true };
            previous = Some(depth);
            next_depth = next;
        }
        if matches!(program, "sh" | "bash" | "zsh" | "dash" | "ksh") {
            if let Some(pair) = args.windows(2).find(|p| p[0].starts_with('-') && p[0].ends_with('c')) {
                if check(&pair[1], root, depth, nesting + 1) {
                    return true;
                }
            }
        }
        for (i, word) in words.iter().enumerate() {
            let path = word
                .split_once('=')
                .filter(|_| word.starts_with('-') || is_assignment(word))
                .map_or(word.as_str(), |(_, value)| value);
            let redirect = i > 0 && matches!(words[i - 1].as_str(), "<" | ">");
            // A plain string printed by echo or printf is data. Patterns
            // can still expand in the shell before either program starts.
            if matches!(program, "echo" | "printf")
                && !redirect
                && start.is_some_and(|n| i > n)
                && !path.contains(['*', '?', '[', '{'])
            {
                continue;
            }
            if matches!(program, "python" | "python3" | "node" | "ruby" | "perl")
                && i > 0
                && matches!(words[i - 1].as_str(), "-c" | "-e" | "-p" | "--eval" | "--print")
            {
                // A quoted path in inline code is an operand too. Do not treat
                // the entire expression (or a program's ordinary stdin) as a path.
                let mut pieces = word.split(['\'', '"']);
                while let (Some(prefix), Some(literal)) = (pieces.next(), pieces.next()) {
                    let change = prefix.trim_end().ends_with("chdir(");
                    if outside(literal, root, depth, change, true) {
                        return true;
                    }
                }
                continue;
            }
            if outside(path, root, depth, cleanup && Some(i) != start && !redirect, lookup) {
                return true;
            }
        }
        depth = next_depth;
    }
    false
}

fn outside(path: &str, root: &Path, depth: usize, cleanup: bool, lookup: bool) -> bool {
    let path = path.strip_prefix("file://").unwrap_or(path);
    if local_depth(path, root, depth).is_some() {
        return false;
    }
    if cleanup || (!path.starts_with('/') && !own_home(path)) {
        return true;
    }
    if own_home(path) {
        // Keep ordinary Open operations such as copying the result to
        // ~/Desktop, and the person's normal tools and configuration.
        return lookup || path.contains(['*', '?', '[', '{']) || path.split('/').any(|p| p == "..");
    }
    let lower = path.to_ascii_lowercase();
    let clean = Path::new(&lower);
    let first = clean
        .components()
        .nth(1)
        .and_then(|c| c.as_os_str().to_str())
        .unwrap_or("");
    matches!(first, "users" | "home")
        || clean.starts_with("/system/volumes/data/users")
        || first.contains(['*', '?', '[', '{'])
        || path.split('/').any(|p| p == "..")
        || lookup && matches!(first, "" | "applications" | "volumes")
}

fn own_home(path: &str) -> bool {
    matches!(path.split('/').next(), Some("~" | "$HOME" | "${HOME}"))
}

/// Lexical, component-wise comparison. A sibling named project-old and a
/// parent traversal after the correct prefix are both outside the project.
fn local_depth(path: &str, root: &Path, mut depth: usize) -> Option<usize> {
    if path.starts_with('~') || own_home(path) || matches!(path.split('/').next(), Some("$OLDPWD" | "${OLDPWD}")) {
        return None;
    }
    let mut relative = Path::new(path);
    if relative.is_absolute() {
        if root.parent().is_none() {
            return None;
        }
        relative = relative.strip_prefix(root).ok()?;
        depth = 0;
    }
    for part in relative.components() {
        match part {
            Component::ParentDir => depth = depth.checked_sub(1)?,
            Component::Normal(name) if name != "$PWD" && name != "${PWD}" => depth += 1,
            _ => {}
        }
    }
    Some(depth)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refuses_lookups_cleanup_and_directory_changes_as_a_whole() {
        let project = Path::new("/Users/ada/Demo Project");
        for line in [
            "cd /Users/*/ 2>/dev/null; cd -; echo ok",
            "ls /Users/*/Documents/*.json || ls .",
            "test -e /Users/someone/Documents/data",
            "echo x >/Users/other/output",
            "cat </Users/other/in",
            "find /users -name x",
            "ls /./Users/*/Folders",
            "cd data || cd ..",
            "cd ./data && cd - && cd ..",
            "cd /Users/* 2>/dev/null || true",
            "python3 -c \"import os; os.chdir('/tmp')\"",
            r#"cd "/Users/ada/Demo Project 2""#,
            r#"cd "/Users/ada/Demo Project"/../other"#,
            "python3 report.py --output=/Users/other/probes",
            "ls //Users/[a-z]*/Desktop",
            "ls /System/Volumes/Data/Users/other",
            "ls ~someone/Documents",
            "find ~ -name test.csv",
            "ls \"${HOME}\"/*",
            "cd",
            "cd 2>/dev/null",
            "cd $HOME",
            "cd /",
            "pushd /Volumes/Other",
            "cd ./tests && cd ../../",
            "rm -f ../saved.dat",
            "rm -rf /tmp/example",
            "cd ./samples && /bin/rm -rf ../../tmp",
            "echo \"$(ls /Users/other)\"",
            "sh -c 'cd /Applications && pwd'",
            r#"python3 -c "import glob; glob.glob('/Users/*/archive.*')""#,
            "python3 - <<'PY'\nfrom pathlib import Path\nprint(Path('/Users').glob('*'))\nPY",
        ] {
            assert!(outside_project(line, project), "accepted {line}");
        }
    }

    #[test]
    fn preserves_local_paths_private_scratch_and_open_tools() {
        let project = Path::new("/Users/ada/Demo Project");
        for line in [
            r#"cd "/Users/ada/Demo Project" && ls */*.txt"#,
            r#"ls /Users/ada/Demo\ Project/build/*"#,
            "mkdir -p build/try && cd build/try && python3 ../../main.py",
            "cd tests && cd .. && ls .",
            r#"cd "$TMPDIR" && pwd"#,
            r#"/bin/rm -rf "$TMPDIR/foo" && rm -rf build/test"#,
            "rm -f build/try 2>/dev/null",
            r#"ls "$PWD"/out/*.json"#,
            "ls /usr/bin && which cargo",
            "find . -name '*.txt' -print",
            "git status && npm install && npm test && cargo test",
            "curl -sO https://example.com/Users/sample && cp sample ~/Desktop/",
            "printf '%s' 'cd /Users/*/'",
            "printf '%s' '/Users/a/Documents'",
            "echo ok # cd /Users/*/",
            "python3 -c \"from pathlib import Path; print(Path('build').glob('*.txt'))\"",
        ] {
            assert!(!outside_project(line, project), "refused {line}");
        }
    }
}
