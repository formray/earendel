//! Grok Build unified. Each review gets a new configuration, no previous
//! trust grants, no shared daemon and no project commands. Inspect starts
//! without stdin. Only a compatible, clean report can unlock the review.
use super::{managed, new_id, unavailable, R};
use serde_json::Value;
use std::fs;
use std::os::unix::fs::DirBuilderExt;
use std::path::{Path, PathBuf};
use std::process::Command;

const CONFIG: &str = "[session]\nload_envrc = false\n[relay]\nenabled = false\n";

pub(super) struct Profile {
    dir: PathBuf,
    sandbox: String,
}

impl Profile {
    pub(super) fn new(account: &Path) -> R<Self> {
        // Keep Unix socket paths short even in the preview's nested HOME.
        let dir = Path::new("/private/tmp").join(format!("eg-{}", new_id()));
        // The CLI needs a policy lock in the root of its own home. A custom
        // profile refuses to start if macOS cannot enforce the requested rules.
        // Login needs a directory grant (the CLI doesn't support file grants).
        // Deny the agent's read/search tools access to both private directories.
        let auth = account.join(".grok");
        let auth = serde_json::to_string(auth.to_str().ok_or_else(unavailable)?)
            .map_err(|_| unavailable())?;
        let sandbox = format!(
            r#"[profiles.earendel]
extends = "minimal"
read_write = ["{}"]
read_only = [{auth}]
workspace_write = false
restrict_network = true
"#,
            dir.display()
        );
        fs::DirBuilder::new().mode(0o700).create(&dir)?;
        let profile = Self { dir, sandbox };
        fs::write(profile.dir.join("config.toml"), CONFIG)?;
        fs::write(profile.dir.join("sandbox.toml"), &profile.sandbox)?;
        Ok(profile)
    }

    pub(super) fn safe(&self, bytes: &[u8], cwd: Option<&Path>) -> bool {
        let Ok(v) = serde_json::from_slice::<Value>(bytes) else {
            return false;
        };
        let empty = |k: &str| v[k].as_array().is_some_and(Vec::is_empty);
        let config = self.dir.join("config.toml");
        v["channel"] == "unified"
            && v["grokVersion"].as_str().is_some_and(|version| {
                version
                    .strip_prefix("2.0.")
                    .and_then(|n| n.parse::<u32>().ok())
                    .is_some_and(|n| n >= 15)
            })
            && cwd.and_then(Path::to_str).is_some_and(|p| v["cwd"] == p)
            && v["projectTrusted"] == true
            && v["loginPolicy"]["apiKeyAuthDisabled"] == true
            && v["loginPolicy"]
                .get("authProviderCommand")
                .is_some_and(Value::is_null)
            && v["permissions"]["loaded"] == 0
            && v["permissions"]["managedSettingsActive"] == false
            && ["hooks", "mcpServers", "plugins", "skills", "lspServers"]
                .into_iter()
                .all(empty)
            && ["configWarnings", "hookLoadErrors", "mcpConfigProblems"]
                .into_iter()
                .all(|k| v.get(k).is_none() || empty(k))
            && v["agents"]
                .as_array()
                .is_some_and(|agents| agents.iter().all(|a| a["source"]["type"] == "builtin"))
            && v["configSources"]["layers"]
                .as_array()
                .is_some_and(|layers| {
                    layers.iter().all(|layer| {
                        layer["note"] == "empty"
                            || (layer["role"] == "user"
                                && layer["path"].as_str() == config.to_str())
                    })
                })
            && fs::read(config).is_ok_and(|bytes| bytes == CONFIG.as_bytes())
            && fs::read(self.dir.join("sandbox.toml"))
                .is_ok_and(|bytes| bytes == self.sandbox.as_bytes())
    }
}

impl Drop for Profile {
    fn drop(&mut self) {
        // The CLI stores session transcripts even in headless mode.
        let _ = fs::remove_dir_all(&self.dir);
    }
}

fn options(command: &mut Command) {
    for name in [
        "GROK_WORKFLOWS",
        "GROK_WRITE_FILE",
        "GROK_CLOUD_AGENTS",
        "GROK_LSP_TOOLS",
        "GROK_LOGIN_ENV",
        "GROK_AGENT_HOST_HOSTED_MCP",
        "GROK_MANAGED_MCPS_ENABLED",
        "GROK_MANAGED_MCP_GATEWAY_TOOLS_ENABLED",
    ] {
        command.env(name, "0");
    }
    for vendor in ["CLAUDE", "CURSOR", "CODEX"] {
        for surface in ["HOOKS", "MCPS", "SKILLS", "RULES", "AGENTS", "SESSIONS"] {
            command.env(format!("GROK_{vendor}_{surface}_ENABLED"), "0");
        }
    }
    command.args(["--no-leader", "--sandbox", "earendel"]);
}

pub(super) fn prepare(inspect: &mut Command, review: &mut Command) -> R<Profile> {
    let account = earendel_sandbox::ffi::password_home().ok_or_else(unavailable)?;
    let profile = Profile::new(Path::new(&account))?;
    let env = managed::grok_environment(Some(&profile.dir)).ok_or_else(unavailable)?;
    configure(inspect, review, &env);
    Ok(profile)
}

fn configure(inspect: &mut Command, review: &mut Command, env: &[(&str, String)]) {
    for command in [&mut *inspect, &mut *review] {
        options(command);
        command.envs(env.iter().cloned());
    }
    inspect.args(["inspect", "--json"]);
    review.args([
        // The built-in allowlist alone retains MCP meta-tools. Only expose
        // the two tools with explicit path-deny rules below.
        "--tools",
        "read_file,grep",
        "--disallowed-tools",
        "CallMcpTool,GetMcpTools,FetchMcpResource,ListMcpResources",
        "--permission-mode",
        "dontAsk",
        "--deny",
        "Bash,Edit,Write,WebFetch,WebSearch,MCPTool",
        "--deny",
        "Read(**/.grok/**),Grep(**/.grok/**),Read(~/.grok/**),Grep(~/.grok/**),Read(~/.grok),Grep(~/.grok)",
        "--deny",
        "Read(/private/tmp/eg-*),Grep(/private/tmp/eg-*),Read(/private/tmp/eg-*/**),Grep(/private/tmp/eg-*/**)",
        // The minimal sandbox also lets the CLI reach system support files.
        "--deny",
        "Read(/etc/grok/**),Read(/private/etc/grok/**),Read(/System/Library/OpenSSL/**),Read(/var/run/**),Read(/private/var/run/**),Read(/Library/Application Support/ClaudeCode/**)",
        "--no-memory",
        "--no-plan",
        "--no-subagents",
        "--disable-web-search",
        "--verbatim",
        "--output-format",
        "json",
        "-p",
    ]);
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::os::unix::fs::MetadataExt;

    #[test]
    fn preflight_and_review_are_isolated_and_the_task_never_becomes_an_option() {
        let mut inspect = earendel_child::command("/usr/bin/true");
        let mut review = earendel_child::command("/usr/bin/true");
        configure(
            &mut inspect,
            &mut review,
            &[("GROK_HOME", "/fixture".into())],
        );
        for cmd in [&inspect, &review] {
            let args: Vec<_> = cmd.get_args().map(|arg| arg.to_str().unwrap()).collect();
            assert!(args.contains(&"--no-leader"));
            assert!(args
                .windows(2)
                .any(|pair| pair == ["--sandbox", "earendel"]));
            assert!(!args.contains(&"--trust") && !args.contains(&"--always-approve"));
            for key in [
                "GROK_WORKFLOWS",
                "GROK_MANAGED_MCPS_ENABLED",
                "GROK_CLAUDE_HOOKS_ENABLED",
                "GROK_CURSOR_HOOKS_ENABLED",
                "GROK_CURSOR_MCPS_ENABLED",
                "GROK_CLAUDE_MCPS_ENABLED",
            ] {
                assert!(cmd
                    .get_envs()
                    .any(|(k, v)| k == key && v == Some("0".as_ref())));
            }
        }
        let args: Vec<_> = inspect
            .get_args()
            .map(|arg| arg.to_str().unwrap())
            .collect();
        assert!(args.ends_with(&["inspect", "--json"]));
        let args: Vec<_> = review.get_args().map(|arg| arg.to_str().unwrap()).collect();
        assert!(args.ends_with(&["--output-format", "json", "-p"]));
        for pair in [
            ["--tools", "read_file,grep"],
            [
                "--disallowed-tools",
                "CallMcpTool,GetMcpTools,FetchMcpResource,ListMcpResources",
            ],
            ["--deny", "Bash,Edit,Write,WebFetch,WebSearch,MCPTool"],
            ["--permission-mode", "dontAsk"],
        ] {
            assert!(args.windows(2).any(|a| a == pair));
        }
        for rule in [
            "Read(~/.grok/**)",
            "Grep(**/.grok/**)",
            "Read(/private/tmp/eg-*/**)",
            "Grep(/private/tmp/eg-*/**)",
            "Read(/private/etc/grok/**)",
        ] {
            assert!(args
                .windows(2)
                .any(|a| a[0] == "--deny" && a[1].split(',').any(|r| r == rule)));
        }
        for flag in [
            "--disable-web-search",
            "--no-memory",
            "--no-plan",
            "--no-subagents",
            "--verbatim",
        ] {
            assert!(args.contains(&flag));
        }
    }

    #[test]
    fn only_a_clean_unified_cli_and_unmodified_private_config_unlock_stdin() {
        let p = Profile::new(Path::new("/Users/person")).unwrap();
        let dir = p.dir.clone();
        let config = dir.join("config.toml");
        assert_eq!(dir.metadata().unwrap().mode() & 0o777, 0o700);
        let mut v = json!({
            "grokVersion":"2.0.15", "channel":"unified", "cwd":"/fixture", "projectTrusted":true,
            "loginPolicy":{"apiKeyAuthDisabled":true,"authProviderCommand":null},
            "permissions":{"loaded":0,"managedSettingsActive":false},
            "agents":[{"source":{"type":"builtin"}}],
            "configSources":{"layers":[{"role":"user","path":config},{"role":"requirements","note":"empty"}]},
            "hooks":[], "mcpServers":[], "plugins":[], "skills":[], "lspServers":[]
        });
        let safe = |data: &Value| p.safe(data.to_string().as_bytes(), Some(Path::new("/fixture")));
        assert!(safe(&v));
        for (field, bad) in [
            ("channel", json!("legacy")),
            ("grokVersion", json!("2.0.1")),
            ("cwd", json!("/other")),
            ("projectTrusted", json!(false)),
            ("hooks", json!([{}])),
            ("mcpServers", json!([{}])),
            ("configWarnings", json!(["unknown key"])),
            ("agents", json!([{"source":{"type":"plugin"}}])),
            ("plugins", json!([{}])),
            (
                "loginPolicy",
                json!({"apiKeyAuthDisabled":true,"authProviderCommand":"unsafe"}),
            ),
            (
                "configSources",
                json!({"layers":[{"role":"project","path":config}]}),
            ),
            (
                "configSources",
                json!({"layers":[{"role":"user","path":"/other"}]}),
            ),
        ] {
            let mut altered = v.clone();
            altered[field] = bad;
            assert!(!safe(&altered), "{field}");
        }
        let sandbox = dir.join("sandbox.toml");
        let policy = fs::read_to_string(&sandbox).unwrap();
        assert!(policy.contains("extends = \"minimal\""));
        assert!(policy.contains("workspace_write = false"));
        assert!(policy.contains(r#"read_only = ["/Users/person/.grok"]"#));
        assert!(policy.contains(&format!("read_write = [\"{}\"]", dir.display())));
        fs::write(&sandbox, "workspace_write = true").unwrap();
        assert!(!safe(&v));
        fs::write(&sandbox, policy).unwrap();
        fs::write(&config, "[mcp_servers.other]").unwrap();
        assert!(!safe(&v));
        fs::write(&config, CONFIG).unwrap();
        v.as_object_mut().unwrap().remove("hooks");
        assert!(!safe(&v));
        drop(p);
        assert!(!dir.exists());
    }
}
