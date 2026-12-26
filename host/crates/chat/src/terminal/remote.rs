// OpenSSH joins the remote command into a shell line. Keep the whole program
// constant and pass only validated literal operands outside its quotes.
const WORKER: &str = r#"'import hashlib, os, shutil, sys
if not (os.isatty(0) and os.isatty(1)):
    sys.exit("Earendel: a remote PTY is required.")
alias, folder = sys.argv[1:]
home = os.environ.get("HOME", "")
if not os.path.isabs(home):
    sys.exit("Earendel: missing remote home directory.")
tmux = shutil.which("tmux")
if not tmux or not os.path.isabs(tmux):
    sys.exit("Earendel: tmux is required on the remote PATH.")
flags = os.O_DIRECTORY | os.O_NOFOLLOW | os.O_RDONLY
try:
    fd = os.open(home, flags)
    for part in folder.split("/"):
        child = os.open(part, flags, dir_fd=fd)
        os.close(fd)
        fd = child
    os.fchdir(fd)
    os.close(fd)
    os.environ["PWD"] = os.getcwd()
except OSError:
    sys.exit("Earendel: project unavailable. Use an existing directory without symbolic links.")
os.environ.pop("TMUX", None)
key = hashlib.sha256((alias + "\0" + folder).encode("ascii")).hexdigest()[:32]
name = "earendel-" + key
os.execv(tmux, [tmux, "-L", name, "-f", "/dev/null", "new-session", "-A", "-s", name])
'"#;

/// Open a remote interactive shell in an existing project. The project is the
/// initial working directory, not a sandbox. Reopening the same pair attaches
/// to the surviving tmux session, with no automatic reconnect or command replay.
pub(crate) fn argv(host: &str, folder: &str) -> Result<Vec<String>, String> {
    let atom = |s: &str| {
        s.len() <= 128
            && s.as_bytes().first().is_some_and(u8::is_ascii_alphanumeric)
            && s.bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
    };
    if !atom(host) || folder.len() > 512 || !folder.split('/').all(atom) {
        return Err("Use a configured SSH alias and a project path relative to the remote home. Start each name with a letter or digit and use only ASCII letters, digits, dot, underscore and hyphen.".into());
    }
    Ok([
        "/usr/bin/ssh",
        "-tt",
        "-oBatchMode=yes",
        "-oStrictHostKeyChecking=yes",
        "-oVerifyHostKeyDNS=no",
        "-oUpdateHostKeys=no",
        "-oForwardAgent=no",
        "-oForwardX11=no",
        "-oClearAllForwardings=yes",
        "-oTunnel=no",
        "-oControlMaster=no",
        "-oControlPath=none",
        "-oPermitLocalCommand=no",
        "-oEscapeChar=none",
        "-oConnectTimeout=10",
        "-oServerAliveInterval=10",
        "-oServerAliveCountMax=2",
        "--",
        host,
        "python3",
        "-I",
        "-B",
        "-S",
        "-c",
        WORKER,
        host,
        folder,
    ]
    .into_iter()
    .map(str::to_owned)
    .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remote_operands_cannot_be_options_or_shell_expressions() {
        assert!(argv("x/y", "src").is_err());
        for invalid in [
            "",
            ".",
            "..",
            ".ssh",
            "-oProxyCommand=x",
            "user@box",
            "x:22",
            "a b",
            "a*",
            "x\n",
            "a\0",
            "é",
            "x;exit",
            "x\x60pwd\x60",
            "x$(pwd)",
            "x'foo",
        ] {
            assert!(argv(invalid, "project").is_err(), "{invalid:?}");
            assert!(
                argv("dev", &format!("src/{invalid}/child")).is_err(),
                "{invalid:?}"
            );
        }
        for path in [
            "/project",
            "~/src",
            "src/",
            "src//lib",
            "src/../other",
            "src/./lib",
        ] {
            assert!(argv("dev", path).is_err());
        }
        assert!(argv(&"a".repeat(129), "src").is_err());
        assert!(argv("dev", &"a".repeat(129)).is_err());
        assert!(argv("dev", &format!("{}a", "a/".repeat(256))).is_err());
    }

    #[test]
    fn remote_ssh_has_a_fixed_worker_strict_trust_and_an_interactive_pty() {
        let args = argv("build-1", "Projects/lib_v1.2").unwrap();
        let end = args.iter().position(|v| v == "--").unwrap();
        assert_eq!(args[0], "/usr/bin/ssh");
        for option in [
            "-tt",
            "-oBatchMode=yes",
            "-oStrictHostKeyChecking=yes",
            "-oForwardAgent=no",
            "-oForwardX11=no",
            "-oClearAllForwardings=yes",
            "-oTunnel=no",
            "-oControlPath=none",
            "-oEscapeChar=none",
            "-oPermitLocalCommand=no",
            "-oUpdateHostKeys=no",
        ] {
            assert!(args[..end].iter().any(|a| a == option), "{option}");
        }
        assert_eq!(WORKER.matches('\'').count(), 2);
        assert_eq!(
            &args[end + 1..],
            [
                "build-1",
                "python3",
                "-I",
                "-B",
                "-S",
                "-c",
                WORKER,
                "build-1",
                "Projects/lib_v1.2"
            ]
        );
        assert_eq!(args, argv("build-1", "Projects/lib_v1.2").unwrap());
    }
}
