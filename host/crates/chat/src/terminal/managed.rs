//! Persistent, explicitly requested Open terminals. The tmux server, never
//! the chat host, owns their PTYs. Its namespace is private to this local
//! account, Earendel profile and canonical workspace. No user tmux config,
//! default server, command text, key injection or inherited host environment.
use crate::store::{new_id, sha256_hex};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

const TMUX: &str = "/opt/homebrew/bin/tmux";
const AGENTS: [&str; 4] = ["codex", "claude", "grok", "hermes"];
pub(super) const PATH: &str = "/opt/homebrew/bin:/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin";
const FORMAT: &str =
    "#{session_name}\t#{session_attached}\t#{pane_dead}\t#{pane_dead_status}\t#{@earendel}";
const MISSING: &str = "Persistent session unavailable for this project.";

pub(super) fn executable(path: &Path) -> bool {
    path.metadata().is_ok_and(|m| {
        m.is_file()
            && m.mode() & 0o022 == 0
            && (m.uid() == 0 || m.uid() == rustix::process::geteuid().as_raw())
            && rustix::fs::access(path, rustix::fs::Access::EXEC_OK).is_ok()
    })
}

/// Resolve only installed tools in known locations. An isolated preview has
/// its own HOME, but the person's locally installed programs still live under
/// the account home. Finding a program never executes it.
pub(super) fn agent(kind: &str) -> Option<String> {
    if !AGENTS.contains(&kind) {
        return None;
    }
    let account = earendel_sandbox::ffi::password_home()
        .map(PathBuf::from)
        .filter(|p| p.is_absolute());
    if kind == "grok" {
        return grok_launcher(&account?);
    }
    [
        PathBuf::from("/opt/homebrew/bin"),
        PathBuf::from("/usr/local/bin"),
    ]
    .into_iter()
    .chain(account.map(|p| p.join(".local/bin")))
    .map(|p| p.join(kind))
    .find(|p| executable(p))
    .and_then(|p| p.into_os_string().into_string().ok())
}

// Keep the launcher's name (the unified binary dispatches on argv[0]).
// A Homebrew namesake or a symlink outside the install isn't this agent.
fn grok_launcher(account: &Path) -> Option<String> {
    let launcher = account.join(".local/bin/grok");
    let target = launcher.canonicalize().ok()?;
    if !target.starts_with(account.join(".grok"))
        || target != account.join(".grok/bin/grok").canonicalize().ok()?
        || !executable(&target)
    {
        return None;
    }
    launcher.into_os_string().into_string().ok()
}

// Claude Code uses the macOS account name for its Keychain entry. In the
// private preview, redirect Claude's configuration separately from HOME.
// Never pass API keys, session credentials or the host's whole environment.
fn claude_profile(
    account: &Path,
    name: &str,
    home: &Path,
    support: &Path,
    preview: bool,
) -> Option<Vec<(&'static str, String)>> {
    if name.is_empty() || name.chars().any(char::is_control) || name.ends_with(';') {
        return None;
    }
    let mut vars = vec![("USER", name.to_owned()), ("LOGNAME", name.to_owned())];
    if preview {
        if !account.is_absolute()
            || home != account.join("Library/Application Support/Earendel Preview 0.8/Home")
            || support != home.join("Library/Application Support/Earendel")
        {
            return None;
        }
        vars.extend([
            ("HOME", account.to_str()?.into()),
            ("CFFIXED_USER_HOME", home.to_str()?.into()),
            ("CLAUDE_CONFIG_DIR", home.join(".claude").to_str()?.into()),
        ]);
    }
    Some(vars)
}

pub(super) fn claude_environment() -> Option<Vec<(&'static str, String)>> {
    let name = std::env::var("USER")
        .or_else(|_| std::env::var("LOGNAME"))
        .ok()?;
    claude_profile(
        Path::new(&earendel_sandbox::ffi::password_home()?),
        &name,
        Path::new(&earendel_sandbox::workspace::home()),
        &earendel_address::support_dir(),
        std::env::var("EARENDEL_PREVIEW_PROFILE").as_deref() == Ok("080"),
    )
}

// Grok can use an existing sign-in independently of its configuration.
// Only the CLI opens its own login file. An unrelated HOME or test profile
// must never be given the Mac account's login.
fn grok_profile(
    account: &Path,
    home: &Path,
    support: &Path,
    preview: bool,
    review: Option<&Path>,
) -> Option<Vec<(&'static str, String)>> {
    let expected = if preview {
        account.join("Library/Application Support/Earendel Preview 0.8/Home")
    } else {
        account.to_owned()
    };
    if !account.is_absolute()
        || home != expected
        || support != home.join("Library/Application Support/Earendel")
    {
        return None;
    }
    let mut vars = vec![
        (
            "GROK_AUTH_PATH",
            account.join(".grok/auth.json").to_str()?.into(),
        ),
        ("GROK_DISABLE_API_KEY_AUTH", "1".into()),
        ("GROK_DISABLE_AUTOUPDATER", "1".into()),
    ];
    if let Some(dir) = review {
        // The macOS sandbox resolves runtime socket exclusions against
        // HOME. GROK_HOME separately scopes settings, grants and sessions.
        vars.extend([
            ("HOME", account.to_str()?.into()),
            ("GROK_HOME", dir.to_str()?.into()),
        ]);
    } else if preview {
        vars.push(("GROK_HOME", home.join(".grok").to_str()?.into()));
    }
    Some(vars)
}

pub(super) fn grok_environment(review: Option<&Path>) -> Option<Vec<(&'static str, String)>> {
    let mut vars = grok_profile(
        Path::new(&earendel_sandbox::ffi::password_home()?),
        Path::new(&earendel_sandbox::workspace::home()),
        &earendel_address::support_dir(),
        std::env::var("EARENDEL_PREVIEW_PROFILE").as_deref() == Ok("080"),
        review,
    )?;
    let name = std::env::var("USER")
        .or_else(|_| std::env::var("LOGNAME"))
        .ok()?;
    if name.is_empty() || name.chars().any(char::is_control) || name.ends_with(';') {
        return None;
    }
    vars.extend([("USER", name.clone()), ("LOGNAME", name)]);
    Some(vars)
}

struct Namespace {
    cwd: PathBuf,
    home: PathBuf,
    label: String,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Metadata {
    nonce: String,
    name: String,
    kind: String,
    host: String,
    folder: String,
}

impl Namespace {
    fn for_project(cwd: &Path) -> Result<Self, String> {
        let home = PathBuf::from(earendel_sandbox::workspace::home());
        let profile = std::env::var_os("EARENDEL_SUPPORT_DIR")
            .filter(|p| !p.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| home.join("Library/Application Support/Earendel"));
        Self::new(cwd, home, &profile)
    }

    fn new(cwd: &Path, home: PathBuf, profile: &Path) -> Result<Self, String> {
        let cwd = cwd.canonicalize().map_err(|_| MISSING)?;
        if !cwd.is_dir() || !home.is_absolute() || !profile.is_absolute() {
            return Err(MISSING.into());
        }
        let profile = profile
            .canonicalize()
            .unwrap_or_else(|_| profile.to_owned());
        let mut key = rustix::process::geteuid().as_raw().to_le_bytes().to_vec();
        for path in [&profile, &cwd] {
            key.push(0);
            key.extend_from_slice(path.as_os_str().as_encoded_bytes());
        }
        // -L uses tmux's private per-uid directory. Keep well below sun_path
        // even for a long project path, and use the same TMPDIR on attach.
        let label = format!("earendel-{}", &sha256_hex(&key)[..40]);
        Ok(Self { cwd, home, label })
    }

    fn prefix(&self) -> Vec<String> {
        [TMUX, "-u", "-L", self.label.as_str(), "-f", "/dev/null"]
            .map(str::to_owned)
            .into()
    }

    fn command(&self) -> Command {
        let mut cmd = Command::new(TMUX);
        cmd.args(&self.prefix()[1..])
            .current_dir(&self.cwd)
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .env_clear()
            .env("HOME", &self.home)
            .env("PATH", PATH)
            .env("SHELL", "/bin/sh")
            .env("LANG", "en_US.UTF-8")
            .env("LC_CTYPE", "en_US.UTF-8")
            .env("TERM", "xterm-256color")
            .env("TMUX_TMPDIR", "/private/tmp");
        cmd
    }

    // The random nonce and metadata live only on this private tmux server.
    // Bind the public id to both. A manual session, a renamed one, a copied
    // tag in another namespace or a stale numeric tmux id is never a target.
    fn id(&self, metadata: &str) -> String {
        let digest = sha256_hex(format!("{}\0{metadata}", self.label).as_bytes());
        format!("tm-{}", &digest[..32])
    }

    fn row(&self, line: &str) -> Option<Value> {
        let mut fields = line.splitn(5, '\t');
        let id = fields.next()?;
        let attached = fields.next()?.parse::<u32>().ok()? > 0;
        let exited = fields.next()? == "1";
        let code = fields.next()?.parse::<i32>().ok();
        let data = fields.next()?;
        if data.is_empty() || data.len() > 8192 || id != self.id(data) {
            return None;
        }
        let tag: Metadata = serde_json::from_str(data).ok()?;
        let mut row = json!({"id":id, "name":tag.name, "kind":tag.kind, "attached":attached});
        if tag.kind == "ssh" {
            row["host"] = json!(tag.host);
            row["folder"] = json!(tag.folder);
        }
        if exited {
            row["exited"] = json!(true);
            row["exit_code"] = json!(code);
        }
        Some(row)
    }

    fn sessions(&self) -> Vec<Value> {
        if !executable(Path::new(TMUX)) {
            return Vec::new();
        }
        let Ok(out) = self
            .command()
            .args(["-N", "list-sessions", "-F", FORMAT])
            .output()
        else {
            return Vec::new();
        };
        if !out.status.success() {
            return Vec::new();
        }
        String::from_utf8_lossy(&out.stdout)
            .lines()
            .filter_map(|line| self.row(line))
            .collect()
    }

    fn target(&self, id: &str) -> Result<String, String> {
        if id.len() != 35
            || !id.starts_with("tm-")
            || !id[3..].bytes().all(|c| c.is_ascii_hexdigit())
            || !self.sessions().iter().any(|row| row["id"] == id)
        {
            return Err(MISSING.into());
        }
        Ok(format!("={id}"))
    }

    fn launch(&self, tag: Metadata, argv: &[String]) -> Result<String, String> {
        if !executable(Path::new(TMUX)) {
            return Err("tmux unavailable.".into());
        }
        // A trailing semicolon is a tmux command separator even in argv.
        if argv.first().is_none_or(|s| !Path::new(s).is_absolute())
            || argv.iter().any(|s| s.ends_with(';') || s.contains('\0'))
        {
            return Err("Invalid terminal arguments.".into());
        }
        let data = serde_json::to_string(&tag).map_err(|_| MISSING)?;
        let id = self.id(&data);
        let target = format!("={id}:");
        let mut cmd = self.command();
        // Always pass two or more program arguments so tmux execs directly,
        // even when an agent has no switches. No shell -c or paste step.
        cmd.args(["new-session", "-d", "-s", &id]);
        // Per-session only, even when reusing an existing tmux server.
        let vars = match tag.kind.as_str() {
            "grok" => grok_environment(None).ok_or(MISSING)?,
            "claude" => claude_environment().ok_or(MISSING)?,
            _ => Vec::new(),
        };
        for (key, value) in vars {
            if value.ends_with(';') {
                return Err(MISSING.into());
            }
            cmd.arg("-e").arg(format!("{key}={value}"));
        }
        cmd.args(["--", "/usr/bin/env"]).args(argv);
        if tag.kind != "shell" {
            cmd.args([
                ";",
                "set-option",
                "-w",
                "-t",
                &target,
                "remain-on-exit",
                "failed",
            ]);
        }
        cmd.args([";", "set-option", "-t", &target, "@earendel", &data]);
        if !cmd
            .stdout(Stdio::null())
            .status()
            .is_ok_and(|s| s.success())
            || self.target(&id).is_err()
        {
            return Err("The program did not start a persistent session.".into());
        }
        Ok(id)
    }

    fn attach(&self, id: &str) -> Result<Vec<String>, String> {
        let target = self.target(id)?;
        let mut argv = self.prefix();
        argv.extend(["-N", "attach-session", "-E", "-t", &target].map(str::to_owned));
        Ok(argv)
    }

    fn stop(&self, id: &str) -> Result<(), String> {
        let target = self.target(id)?;
        if self
            .command()
            .args(["-N", "kill-session", "-t", &target])
            .stdout(Stdio::null())
            .status()
            .is_ok_and(|s| s.success())
        {
            Ok(())
        } else {
            Err(MISSING.into())
        }
    }
}

pub(crate) fn list(cwd: &Path) -> Value {
    let sessions = Namespace::for_project(cwd)
        .map(|ns| ns.sessions())
        .unwrap_or_default();
    let agents: Vec<_> = AGENTS
        .into_iter()
        .filter(|kind| agent(kind).is_some())
        .collect();
    json!({"tmux":executable(Path::new(TMUX)), "agents":agents, "sessions":sessions})
}

pub(crate) fn create(
    cwd: &Path,
    name: &str,
    kind: &str,
    host: &str,
    folder: &str,
) -> Result<String, String> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > 64 || name.chars().any(char::is_control) {
        return Err("Choose a single-line name with 1 to 64 characters.".into());
    }
    if kind != "ssh" && (!host.is_empty() || !folder.is_empty()) {
        return Err("Only SSH sessions accept a host and remote folder.".into());
    }
    let argv = match kind {
        "shell" => vec![crate::workspace::shell::login_shell(), "-l".to_owned()],
        "codex" | "claude" | "grok" | "hermes" => vec![agent(kind)
            .ok_or_else(|| format!("{kind} is missing from the application folders."))?],
        "ssh" => {
            let mut args = super::remote::argv(host, folder)?;
            // An operator may start the host with a separate, trusted SSH
            // configuration. Never select one from the workspace or HTTP.
            if let Some(path) = std::env::var_os("EARENDEL_SSH_CONFIG") {
                apply_ssh_config(&mut args, Path::new(&path))?;
            }
            args
        }
        _ => return Err("Terminal type unavailable.".into()),
    };
    let tag = Metadata {
        nonce: new_id(),
        name: name.into(),
        kind: kind.into(),
        host: host.into(),
        folder: folder.into(),
    };
    Namespace::for_project(cwd)?.launch(tag, &argv)
}

fn apply_ssh_config(args: &mut Vec<String>, path: &Path) -> Result<(), String> {
    let bad = "The SSH configuration must be a trusted, private absolute file.";
    let file = path.symlink_metadata().map_err(|_| bad)?;
    if !path.is_absolute()
        || !file.is_file()
        || file.mode() & 0o022 != 0
        || ![0, rustix::process::geteuid().as_raw()].contains(&file.uid())
    {
        return Err(bad.into());
    }
    let value = path.to_str().ok_or(bad)?;
    if value.chars().any(char::is_control) || value.ends_with(';') {
        return Err(bad.into());
    }
    args.splice(1..1, ["-F".to_owned(), value.to_owned()]);
    Ok(())
}

pub(crate) fn attach(cwd: &Path, id: &str) -> Result<Vec<String>, String> {
    Namespace::for_project(cwd)?.attach(id)
}

pub(crate) fn stop(cwd: &Path, id: &str) -> Result<(), String> {
    Namespace::for_project(cwd)?.stop(id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        fs,
        time::{Duration, Instant},
    };

    fn tag(name: &str, kind: &str) -> Metadata {
        Metadata {
            nonce: new_id(),
            name: name.into(),
            kind: kind.into(),
            host: String::new(),
            folder: String::new(),
        }
    }

    fn wait_for(mut condition: impl FnMut() -> bool) {
        let start = Instant::now();
        while !condition() {
            assert!(
                start.elapsed() < Duration::from_secs(3),
                "tmux did not reach the expected state"
            );
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    #[test]
    fn claude_keychain_uses_the_account_and_keeps_preview_settings_private() {
        let account = Path::new("/Users/person");
        let home = account.join("Library/Application Support/Earendel Preview 0.8/Home");
        let support = home.join("Library/Application Support/Earendel");
        let env = claude_profile(account, "person", &home, &support, true)
            .unwrap()
            .into_iter()
            .collect::<std::collections::BTreeMap<_, _>>();
        assert_eq!(env["HOME"], "/Users/person");
        assert_eq!(env["USER"], "person");
        assert_eq!(env["LOGNAME"], "person");
        assert_eq!(
            env["CLAUDE_CONFIG_DIR"],
            home.join(".claude").to_str().unwrap()
        );
        assert_eq!(env["CFFIXED_USER_HOME"], home.to_str().unwrap());
        assert_eq!(env.len(), 5);
        assert!(claude_profile(account, "person", &home, &home, true).is_none());
        assert!(claude_profile(account, "person", account, &support, true).is_none());
        let regular = claude_profile(account, "person", &home, &support, false).unwrap();
        assert!(regular
            .iter()
            .all(|(k, _)| matches!(*k, "USER" | "LOGNAME")));
    }

    #[test]
    fn grok_launcher_is_the_installed_unified_program() {
        use std::os::unix::fs::{symlink, PermissionsExt};
        let root = std::env::temp_dir().join(format!("grok-launch-{}", new_id()));
        fs::create_dir_all(root.join(".local/bin")).unwrap();
        let root = root.canonicalize().unwrap();
        let launcher = root.join(".local/bin/grok");
        let target = root.join(".grok/bin/grok");
        fs::create_dir_all(target.parent().unwrap()).unwrap();
        symlink(&target, &launcher).unwrap();
        symlink("/usr/bin/true", &target).unwrap();
        assert!(grok_launcher(&root).is_none());
        fs::remove_file(&target).unwrap();
        fs::write(&target, "fixture").unwrap();
        fs::set_permissions(&target, fs::Permissions::from_mode(0o700)).unwrap();
        assert_eq!(grok_launcher(&root).as_deref(), launcher.to_str());
        fs::set_permissions(&target, fs::Permissions::from_mode(0o777)).unwrap();
        assert!(grok_launcher(&root).is_none());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn grok_uses_a_login_path_only_for_the_account_or_its_exact_preview() {
        let account = Path::new("/Users/person");
        let home = account.join("Library/Application Support/Earendel Preview 0.8/Home");
        let support = home.join("Library/Application Support/Earendel");
        let review = Path::new("/private/tmp/eg-fixture");
        for dir in [Some(review), None] {
            let env = grok_profile(account, &home, &support, true, dir)
                .unwrap()
                .into_iter()
                .collect::<std::collections::BTreeMap<_, _>>();
            assert_eq!(env["GROK_AUTH_PATH"], "/Users/person/.grok/auth.json");
            assert_eq!(env["GROK_DISABLE_API_KEY_AUTH"], "1");
            assert_eq!(env["GROK_DISABLE_AUTOUPDATER"], "1");
            assert!(!env.contains_key("GROK_AUTH") && !env.contains_key("XAI_API_KEY"));
            if let Some(dir) = dir {
                assert_eq!(env["HOME"], "/Users/person");
                assert_eq!(env["GROK_HOME"], dir.to_str().unwrap());
            } else {
                assert!(!env.contains_key("HOME"));
                assert_eq!(env["GROK_HOME"], home.join(".grok").to_str().unwrap());
            }
            assert!(grok_profile(account, &home, &support, false, dir).is_none());
            assert!(grok_profile(account, &home, &home, true, dir).is_none());
            assert!(grok_profile(account, account, &support, true, dir).is_none());
        }
        assert!(grok_profile(
            account,
            account,
            &account.join("Library/Application Support/Earendel"),
            false,
            None
        )
        .is_some());
        assert!(agent("grok-build").is_none());
        assert!(agent("../grok").is_none());
    }

    #[test]
    fn managed_ssh_uses_only_the_operators_explicit_configuration() {
        use std::os::unix::fs::{symlink, PermissionsExt};
        let dir = std::env::temp_dir().join(format!("earendel-config-{}", new_id()));
        fs::create_dir(&dir).unwrap();
        let path = dir.join("test config");
        fs::write(&path, "Host dev\n").unwrap();
        let mut args = super::super::remote::argv("dev", "one").unwrap();
        let initial = args.clone();
        assert!(apply_ssh_config(&mut args, &dir).is_err());
        symlink(&path, dir.join("link")).unwrap();
        assert!(apply_ssh_config(&mut args, &dir.join("link")).is_err());
        fs::set_permissions(&path, fs::Permissions::from_mode(0o660)).unwrap();
        assert!(apply_ssh_config(&mut args, &path).is_err());
        assert_eq!(args, initial);
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
        apply_ssh_config(&mut args, &path).unwrap();
        assert_eq!(&args[..3], ["/usr/bin/ssh", "-F", path.to_str().unwrap()]);
        assert_eq!(&args[3..], &initial[1..]);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn managed_argv_rejects_freeform_programs_and_wrong_operands() {
        let cwd = Path::new("/");
        assert!(create(cwd, "Demo", "echo hello", "", "").is_err());
        assert!(create(cwd, "Demo", "shell", "host", "").is_err());
        assert!(create(cwd, "Demo", "ssh", "-oProxyCommand=x", "src").is_err());
        assert!(create(cwd, "one\ntwo", "shell", "", "").is_err());
        assert!(agent("../codex").is_none());
    }

    #[test]
    fn managed_tmux_survives_two_client_losses_and_rejects_foreign_sessions() {
        if !executable(Path::new(TMUX)) {
            eprintln!("Optional Homebrew tmux not installed");
            return;
        }
        let root = std::env::temp_dir().join(format!("earendel-managed-{}", new_id()));
        fs::create_dir(&root).unwrap();
        let root = root.canonicalize().unwrap();
        let dir = root.join("Project ü");
        fs::create_dir(&dir).unwrap();
        let fresh = || Namespace::new(&dir, root.clone(), &root).unwrap();
        struct PrivateServer(Namespace);
        impl Drop for PrivateServer {
            fn drop(&mut self) {
                // Unique project, profile, socket and HOME owned by this test only.
                let _ = self.0.command().args(["-N", "kill-server"]).status();
                let _ = fs::remove_dir_all(&self.0.home);
            }
        }
        let private = PrivateServer(fresh());
        let ns = &private.0;
        let name = "Prova è \"A\"";
        let id = ns
            .launch(tag(name, "shell"), &["/bin/sh".into(), "-l".into()])
            .unwrap();
        let home = ns
            .command()
            .args(["-N", "show-environment", "-g", "HOME"])
            .output()
            .unwrap();
        assert_eq!(
            String::from_utf8(home.stdout).unwrap().trim(),
            format!("HOME={}", root.display())
        );
        let pane = || {
            ns.command()
                .args([
                    "-N",
                    "display-message",
                    "-p",
                    "-t",
                    &format!("={id}:"),
                    "#{pane_pid}",
                ])
                .output()
                .unwrap()
                .stdout
        };
        let original = pane();
        assert!(!original.is_empty());
        for _ in 0..2 {
            let client = fresh();
            let argv = client.attach(&id).unwrap();
            assert!(!argv.iter().any(|a| a == "-d" || a == "send-keys"));
            let launch = crate::terminal::Launch {
                shell: TMUX.into(),
                cwd: dir.clone(),
                typed: None,
                conversation_id: None,
                level: crate::model::TerminalLevel::Open,
                fence: None,
                env: [
                    ("TERM", "xterm-256color"),
                    ("LANG", "en_US.UTF-8"),
                    ("TMUX_TMPDIR", "/private/tmp"),
                    ("HOME", root.to_str().unwrap()),
                    ("SHELL", "/bin/sh"),
                ]
                .map(|(key, value)| (key.to_owned(), value.to_owned()))
                .into(),
            };
            let (master, mut child) = crate::terminal::spawn(&launch, 100, 28, Some(argv)).unwrap();
            wait_for(|| {
                client
                    .sessions()
                    .iter()
                    .any(|r| r["id"] == id && r["attached"] == true)
            });
            drop(master);
            wait_for(|| child.try_wait().unwrap().is_some());
            wait_for(|| {
                client
                    .sessions()
                    .iter()
                    .any(|r| r["name"] == name && r["attached"] == false)
            });
            assert_eq!(
                pane(),
                original,
                "the programs in the session must not restart"
            );
        }
        let foreign = format!("tm-{}", new_id());
        assert!(ns
            .command()
            .args([
                "new-session",
                "-d",
                "-s",
                &foreign,
                "--",
                "/bin/sleep",
                "30"
            ])
            .status()
            .unwrap()
            .success());
        assert_eq!(ns.sessions().len(), 1);
        for fake in [&foreign[..], "$0", "=*", &id[..10]] {
            assert!(ns.attach(fake).is_err());
            assert!(ns.stop(fake).is_err());
        }
        let other_profile = Namespace::new(&dir, root.clone(), &dir).unwrap();
        let other_project = Namespace::new(&root, root.clone(), &root).unwrap();
        for other in [other_profile, other_project] {
            assert!(other.sessions().is_empty());
            assert!(other.attach(&id).is_err());
            assert!(other.stop(&id).is_err());
        }
        let failed = ns
            .launch(tag("fixture", "claude"), &["/usr/bin/false".into()])
            .unwrap();
        wait_for(|| {
            ns.sessions()
                .iter()
                .any(|r| r["id"] == failed && r["exited"] == true && r["exit_code"] == 1)
        });
        assert!(
            ns.attach(&failed).is_ok(),
            "an early exit keeps its terminal output"
        );
        ns.stop(&failed).unwrap();
        fresh().stop(&id).unwrap();
        assert!(ns.attach(&id).is_err());
        assert!(ns.stop(&id).is_err());
        assert!(ns
            .command()
            .args(["-N", "has-session", "-t", &format!("={foreign}")])
            .status()
            .unwrap()
            .success());
    }
}
