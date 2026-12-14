//! A shell a person types in at the protected level: the chat's Terminal panel when the person's
//! terminal level is «Protected» or «Ask» (chat protocol §4.3). It runs inside the same fence as a
//! job's command at that level ([`crate::terminal`]): the project folder writable, the Mac's
//! programs and the host's (the project's Python first), no network but the leased ports and the
//! registry proxy, nothing of the Mac read or written outside the project and the tool folders, its
//! own private home. The fence holds for as long as the terminal is open; what the shell leaves
//! running is swept when it closes, as after a job's command.
//!
//! The shell is interactive but not a login shell: `/etc/zprofile`'s `path_helper` would put
//! `/usr/bin` before the host's programs. The private home has none of the person's dotfiles.

use std::collections::BTreeMap;
use std::path::PathBuf;

use crate::exec::uuid4_hex;
use crate::ports::TestPorts;
use crate::workspace::Workspace;

/// A fenced shell ready to start on a terminal; dropping it ends the fence (its processes swept,
/// its ports released, its private folders removed).
pub struct FencedShell {
    sandbox_exec: String,
    policy: String,
    env: Vec<(String, String)>,
    /// `.earendel-tmp/<id>` in the project: the policy file and the run's private home.
    private: PathBuf,
    /// `.earendel/bin-<id>`: links to the host's programs.
    programs: PathBuf,
    ports: TestPorts,
    marker: Option<String>,
    root: String,
    live: Option<crate::live::LiveRun>,
}

impl FencedShell {
    /// The command that starts `shell` fenced on the terminal whose device is `tty` (the PTY's own
    /// end, which only this shell may use: no other terminal of the Mac is opened or controlled).
    pub fn command(&self, shell: &str, tty: &str) -> std::io::Result<Vec<String>> {
        let rule = format!("(allow file-read* file-write* file-ioctl (literal {}))", crate::policy::quote(tty));
        let file = self.private.join("terminal.sb");
        std::fs::write(&file, format!("{}\n{rule}\n", self.policy))?;
        Ok(vec![self.sandbox_exec.clone(), "-f".into(), file.to_string_lossy().into_owned(), shell.into(), "-i".into()])
    }

    /// The shell's environment: a fenced run's (private home, the host's PATH, the leased ports).
    pub fn env(&self) -> &[(String, String)] {
        &self.env
    }

    /// The shell started with process group `group`: it ends with the host, as a running job's
    /// command does ([`crate::live`]).
    pub fn started(&mut self, group: i32) {
        self.live = self.marker.as_deref().map(|m| crate::live::enter(m, group, &self.root));
    }
}

impl Drop for FencedShell {
    fn drop(&mut self) {
        if let Some(marker) = &self.marker {
            crate::sweep::sweep_marker(marker);
        }
        self.live = None;
        self.ports.close();
        let _ = std::fs::remove_dir_all(&self.private);
        let _ = std::fs::remove_dir_all(&self.programs);
    }
}

impl Workspace {
    /// A shell for this project at the protected level, or why it cannot be fenced.
    pub fn fenced_shell(&mut self) -> Result<FencedShell, String> {
        if self.terminal != crate::terminal::Terminal::Protected {
            return Err("the workspace is not at the protected level".into());
        }
        let Some(sandbox_exec) = self.tool_path("sandbox-exec") else {
            return Err("sandbox-exec is not available on this Mac".into());
        };
        let ports = TestPorts::lease().map_err(|e| e.to_string())?;
        let id = uuid4_hex();
        self.root.mkdir(&format!(".earendel-tmp/{id}")).map_err(|e| format!("the shell's private folder: {e:?}"))?;
        // From here on the shell's drop removes its folders and releases its ports, whatever fails.
        let mut shell = FencedShell {
            sandbox_exec,
            policy: String::new(),
            env: Vec::new(),
            private: PathBuf::from(self.path_of(&format!(".earendel-tmp/{id}"))),
            programs: PathBuf::from(self.path_of(&format!(".earendel/bin-{id}"))),
            ports,
            marker: None,
            root: self.root_text.clone(),
            live: None,
        };
        let step = shell.private.join("command");
        std::fs::create_dir(&step).map_err(|e| e.to_string())?;
        if !self.probe(&step, false, false, false, true).map_err(|e| e.to_string())? {
            return Err("the sandbox does not start on this Mac".into());
        }
        let leased: Vec<i64> = shell.ports.ports.iter().map(|&p| i64::from(p)).collect();
        let registries = self.registries.resolve();
        let fence = self.protected_fence(&shell.programs, &step, &BTreeMap::new(), &leased, registries).map_err(|e| e.to_string())?;
        let path = shell.programs.to_string_lossy().into_owned();
        let mut env = self.sandbox().environment(&step, &shell.ports.ports, Some(&path), true, registries).map_err(|e| e.to_string())?;
        crate::exec::set(&mut env, "PYTHONPATH", crate::exec::leased_python_path(&step).map_err(|e| e.to_string())?);
        if let Some(config) = &fence.cargo_config {
            crate::exec::write_cargo_config(&env, config).map_err(|e| e.to_string())?;
        }
        for (key, value) in fence.env_set {
            crate::exec::set(&mut env, &key, value);
        }
        shell.ports.hand_over();
        shell.marker = crate::policy::policy_marker(&fence.policy);
        shell.policy = fence.policy;
        shell.env = env;
        Ok(shell)
    }
}
