//! How a terminal's shell starts (contract §4.3), the Swift panel's rules (ShellTerminal.swift):
//! the person's login shell, the host's environment as a terminal sets it, and the project's own
//! Python entered first.

use std::collections::BTreeMap;
use std::path::Path;

/// Variables a person's own list never sets: the shell and the terminal set them.
pub const RESERVED: &[&str] = &["PATH", "HOME", "SHELL", "PWD", "OLDPWD", "TERM", "TERM_PROGRAM", "USER", "LOGNAME", "TMPDIR"];

/// The variables of the preference `EarendelTerminalEnv` (1.21.0), today's rules (ArcSettings.swift
/// `WorkspaceSettings.parse`): `NAME=value` lines, blank lines and `#` comments skipped; a bad name, a
/// reserved or Earendel's one, one that makes the shell run code, or one that looks like a secret's is
/// a problem, with its reason (secrets belong in the Keychain). A value keeps 1000 characters.
pub fn preference_env(text: &str) -> (BTreeMap<String, String>, Vec<String>) {
    let mut env = BTreeMap::new();
    let mut problems = Vec::new();
    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((name, value)) = line.split_once('=') else {
            problems.push(format!("«{line}»: no = in it"));
            continue;
        };
        let name = name.trim();
        let mut chars = name.chars();
        let named = chars.next().is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
            && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
            && name.len() <= 64;
        if !named {
            problems.push(format!("«{name}» is not a variable name"));
        } else if RESERVED.contains(&name) || name.starts_with("EARENDEL_") {
            problems.push(format!("{name} is set by Earendel"));
        } else if runs_code(name) {
            problems.push(format!("{name} makes the shell run programs: set it in your shell's profile if you need it"));
        } else if ["KEY", "TOKEN", "SECRET", "PASSWORD", "PASSWD"].iter().any(|w| name.to_ascii_uppercase().contains(w)) {
            problems.push(format!("{name} looks like a secret: keys are not kept here"));
        } else {
            env.insert(name.to_string(), value.chars().take(1000).collect());
        }
    }
    (env, problems)
}

/// Variables that make the shell or a program load and run code (a library, a startup file, an
/// interpreter's options): never from a preference.
fn runs_code(name: &str) -> bool {
    let upper = name.to_ascii_uppercase();
    ["DYLD_", "LD_", "PYTHON", "PERL", "RUBY", "NODE_", "GIT_", "BASH_", "ZDOTDIR", "PROMPT_COMMAND", "PS4"].iter().any(|p| upper.starts_with(p))
        || ["ENV", "PAGER", "MANPAGER", "EDITOR", "VISUAL", "SHELLOPTS", "IFS", "FPATH", "LESSOPEN", "LESSCLOSE"].contains(&upper.as_str())
        || upper.ends_with("_PAGER")
        || upper.ends_with("_EDITOR")
}

/// The person's login shell: their account's, else `$SHELL`, else zsh.
pub fn login_shell() -> String {
    let executable = |path: &str| {
        use std::os::unix::fs::PermissionsExt;
        std::fs::metadata(path).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
    };
    // SAFETY: getpwuid's entry is read at once, before any other call could reuse it.
    let account = unsafe {
        let entry = libc::getpwuid(libc::getuid());
        (!entry.is_null() && !(*entry).pw_shell.is_null()).then(|| std::ffi::CStr::from_ptr((*entry).pw_shell).to_string_lossy().into_owned())
    };
    account
        .filter(|s| executable(s))
        .or_else(|| std::env::var("SHELL").ok().filter(|s| executable(s)))
        .unwrap_or_else(|| "/bin/zsh".into())
}

/// The shell's environment: `host` (the host's own) without Earendel's variables and `OLDPWD`, then
/// the person's `extra` (none of [`RESERVED`] or Earendel's), then `fence` (a fenced run's: its
/// private home, PATH and leased ports, all kept), then the terminal's own, which win.
pub fn environment(shell: &str, dir: &Path, host: impl IntoIterator<Item = (String, String)>, fence: &[(String, String)], extra: &BTreeMap<String, String>) -> BTreeMap<String, String> {
    let ours = |key: &str| key.starts_with("EARENDEL_");
    let mut values: BTreeMap<String, String> = host.into_iter().filter(|(k, _)| !ours(k) && k != "OLDPWD").collect();
    for (key, value) in extra.iter().filter(|(k, _)| !ours(k) && !RESERVED.contains(&k.as_str())) {
        values.insert(key.clone(), value.clone());
    }
    values.extend(fence.iter().cloned());
    for (key, value) in [("TERM", "xterm-256color"), ("COLORTERM", "truecolor"), ("TERM_PROGRAM", "Earendel"), ("SHELL", shell)] {
        values.insert(key.into(), value.into());
    }
    values.insert("PWD".into(), dir.display().to_string());
    values.entry("LANG".into()).or_insert_with(|| "it_IT.UTF-8".into());
    if !values.contains_key("HOME") {
        values.insert("HOME".into(), std::env::var("HOME").unwrap_or_else(|_| "/".into()));
    }
    values
}

/// What the shell is given to type first in a folder whose programs use the project's own Python
/// (`build/venv`, where Arc's jobs install libraries), so `python3 main.py` runs as it ran in the
/// job. The login profile rewrites PATH, so it is typed after it. None without that environment.
pub fn activation(dir: &Path, shell: &str) -> Option<String> {
    let fish = Path::new(shell).file_name().is_some_and(|n| n == "fish");
    let script = if fish { "build/venv/bin/activate.fish" } else { "build/venv/bin/activate" };
    dir.join(script).is_file().then(|| format!("{}{script}\r", if fish { "source " } else { ". " }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pairs(list: &[(&str, &str)]) -> Vec<(String, String)> {
        list.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()
    }

    #[test]
    fn the_environment_is_the_hosts_as_a_terminal_sets_it() {
        let base = pairs(&[("PATH", "/usr/bin"), ("HOME", "/Users/p"), ("EARENDEL_TOKEN", "x"), ("OLDPWD", "/old"), ("LANG", "en_US.UTF-8"), ("TERM", "dumb")]);
        let extra: BTreeMap<String, String> = pairs(&[("JAVA_HOME", "/opt/java"), ("PATH", "/tmp"), ("TERM", "dumb"), ("EARENDEL_X", "1"), ("TMPDIR", "/x")]).into_iter().collect();
        let env = environment("/bin/zsh", Path::new("/p/demo"), base, &[], &extra);
        assert_eq!(env.get("JAVA_HOME").map(String::as_str), Some("/opt/java"));
        assert_eq!(env.get("PATH").map(String::as_str), Some("/usr/bin"), "a reserved name is not the person's");
        assert!(!env.keys().any(|k| k.starts_with("EARENDEL_") || k == "OLDPWD" || k == "TMPDIR"), "{env:?}");
        let get = |k: &str| env.get(k).map(String::as_str);
        assert_eq!((get("TERM"), get("COLORTERM"), get("TERM_PROGRAM"), get("SHELL")), (Some("xterm-256color"), Some("truecolor"), Some("Earendel"), Some("/bin/zsh")));
        assert_eq!((get("PWD"), get("LANG"), get("HOME")), (Some("/p/demo"), Some("en_US.UTF-8"), Some("/Users/p")));
        let bare = environment("/bin/zsh", Path::new("/p"), Vec::new(), &[], &BTreeMap::new());
        assert_eq!(bare.get("LANG").map(String::as_str), Some("it_IT.UTF-8"));
        assert!(bare.contains_key("HOME"));
        // A fence's own variables are kept and win over the person's.
        let fence = pairs(&[("EARENDEL_TEST_PORTS", "40001"), ("HOME", "/private/home"), ("JAVA_HOME", "/fence")]);
        let fenced = environment("/bin/zsh", Path::new("/p"), Vec::new(), &fence, &extra);
        let get = |k: &str| fenced.get(k).map(String::as_str);
        assert_eq!((get("EARENDEL_TEST_PORTS"), get("HOME"), get("JAVA_HOME"), get("TERM")), (Some("40001"), Some("/private/home"), Some("/fence"), Some("xterm-256color")));
    }

    #[test]
    fn the_projects_python_is_entered_first_when_it_exists() {
        let dir = std::env::temp_dir().join(format!("earendel-shell-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("build/venv/bin")).unwrap();
        assert_eq!(activation(&dir, "/bin/zsh"), None);
        std::fs::write(dir.join("build/venv/bin/activate"), "").unwrap();
        assert_eq!(activation(&dir, "/bin/zsh").as_deref(), Some(". build/venv/bin/activate\r"));
        assert_eq!(activation(&dir, "/opt/homebrew/bin/fish"), None);
        std::fs::write(dir.join("build/venv/bin/activate.fish"), "").unwrap();
        assert_eq!(activation(&dir, "/opt/homebrew/bin/fish").as_deref(), Some("source build/venv/bin/activate.fish\r"));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
