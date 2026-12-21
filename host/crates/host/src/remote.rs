//! Run a fixed project check on a configured SSH host and revisit its receipt.
//! This is an explicit CLI operation. No model or chat can choose a destination.
#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, path::Path, process::Command, time::Duration};

    fn request(words: &str) -> Result<Request, String> {
        Request::parse(
            &words
                .split_whitespace()
                .map(str::to_owned)
                .collect::<Vec<_>>(),
        )
    }

    fn local(home: &Path, words: &str) -> String {
        let r = request(words).unwrap();
        let out = Command::new("/bin/sh")
            .arg("-c")
            .arg(SCRIPT)
            .arg("worker")
            .args(r.remote_args())
            .env("HOME", home)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8(out.stdout).unwrap()
    }

    #[test]
    fn remote_check_refuses_options_escapes_and_arbitrary_programs() {
        for args in [
            "start -V app python_test r1",
            "start mac ../outside node_test r1",
            "start mac app x r1",
            "start mac app python_test ../id",
            "start mac app;date python_test r1",
            "status mac app r1 x",
            "status other@host app r1",
        ] {
            assert!(request(args).is_err(), "{args}");
        }
    }

    #[test]
    fn remote_check_accepts_only_an_explicit_absolute_config_file() {
        let root = std::env::temp_dir().join(earendel_chat::store::new_id());
        fs::create_dir_all(&root).unwrap();
        let file = root.join("private settings");
        fs::write(&file, "Host fixture\n").unwrap();
        let link = root.join("link");
        std::os::unix::fs::symlink(&file, &link).unwrap();
        for action in ["status fixture app r1", "start fixture app python_test r1"] {
            let parse = |path: &Path| {
                let mut args = vec!["--ssh-config".to_string(), path.display().to_string()];
                args.extend(action.split_whitespace().map(str::to_owned));
                Request::parse(&args)
            };
            for bad in [Path::new("relative"), &root, &link, &root.join("missing")] {
                assert!(parse(bad).is_err());
            }
            assert!(parse(&file).is_ok());
        }
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn remote_check_disconnect_then_status_never_restarts_a_build() {
        let root = std::env::temp_dir().join(earendel_chat::store::new_id());
        let project = root.join("source");
        fs::create_dir_all(&project).unwrap();
        fs::write(project.join("test_sample.py"), "import unittest, time\nclass Case(unittest.TestCase):\n def test_value(self):\n  with open('count', 'a') as f: f.write('x')\n  time.sleep(0.3)\n  self.assertEqual(4,5)\n").unwrap();
        assert!(local(&root, "start machine source python_test trial").contains("started"));
        assert!(local(&root, "start machine source python_test trial").contains("existing"));
        let mut reply = String::new();
        for _ in 0..100 {
            reply = local(&root, "status machine source trial");
            if reply.contains("finished") {
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        assert!(
            reply.contains("finished")
                && reply.contains("exit=1")
                && reply.contains("AssertionError"),
            "{reply}"
        );
        assert_eq!(fs::read_to_string(project.join("count")).unwrap(), "x");
        assert!(local(&root, "start machine source python_test trial").contains("existing"));
        fs::remove_dir_all(&root).unwrap();
    }
}

use std::io::Write;
use std::process::Stdio;

const USAGE: &str = "earendel-host remote [--ssh-config FILE] start HOST PROJECT {python_test|node_test|cargo_test|cargo_build} RUN_ID\nearendel-host remote [--ssh-config FILE] status HOST PROJECT RUN_ID";
struct Request {
    config: Option<String>,
    host: String,
    project: String,
    id: String,
    profile: Option<String>,
}
impl Request {
    fn parse(args: &[String]) -> Result<Self, String> {
        let (config, args) = match args {
            [flag, file, rest @ ..] if flag == "--ssh-config" => {
                let path = std::path::Path::new(file);
                if !path.is_absolute() || !path.symlink_metadata().is_ok_and(|m| m.is_file()) {
                    return Err(
                        "Choose an absolute path to a trusted SSH configuration file.".into(),
                    );
                }
                (Some(file.clone()), rest)
            }
            _ => (None, args),
        };
        let (host, project, profile, id) = match args {
            [verb, h, p, check, id]
                if verb == "start"
                    && matches!(
                        check.as_str(),
                        "python_test" | "node_test" | "cargo_test" | "cargo_build"
                    ) =>
            {
                (h, p, Some(check.clone()), id)
            }
            [verb, h, p, id] if verb == "status" => (h, p, None, id),
            _ => return Err(USAGE.into()),
        };
        // OpenSSH joins the remote command's arguments for a login shell.
        // Accept only literal operands, including after any path separator.
        let atom = |s: &str| {
            s.len() <= 128
                && s.as_bytes().first().is_some_and(u8::is_ascii_alphanumeric)
                && s.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
        };
        if !atom(host) || !atom(id) || project.len() > 512 || !project.split('/').all(atom) {
            return Err("Use a configured SSH alias, a project path relative to the remote home and an alphanumeric run ID.".into());
        }
        Ok(Self {
            config,
            host: host.clone(),
            project: project.clone(),
            profile,
            id: id.clone(),
        })
    }

    fn remote_args(&self) -> Vec<&str> {
        let mut v = vec![
            if self.profile.is_some() {
                "start"
            } else {
                "status"
            },
            self.project.as_str(),
            self.id.as_str(),
        ];
        if let Some(profile) = &self.profile {
            v.push(profile);
        }
        v
    }

    fn run(&self) -> Result<i32, String> {
        let mut ssh = earendel_child::command("/usr/bin/ssh");
        if let Some(config) = &self.config {
            ssh.arg("-F").arg(config);
        }
        let mut child = ssh
            .args([
                "-T",
                "-oBatchMode=yes",
                "-oStrictHostKeyChecking=yes",
                "-oForwardAgent=no",
                "-oForwardX11=no",
                "-oClearAllForwardings=yes",
                "-oConnectTimeout=10",
                "-oServerAliveInterval=10",
                "-oServerAliveCountMax=2",
                "--",
            ])
            .arg(&self.host)
            .args(["sh", "-s", "--"])
            .args(self.remote_args())
            .stdin(Stdio::piped())
            .spawn()
            .map_err(|e| e.to_string())?;
        let sent = child.stdin.take().unwrap().write_all(SCRIPT.as_bytes());
        let status = child.wait().map_err(|e| e.to_string())?;
        sent.map_err(|e| e.to_string())?;
        Ok(status.code().unwrap_or(1))
    }
}
pub fn cli(args: &[String]) -> i32 {
    match Request::parse(args).and_then(|r| r.run()) {
        Ok(code) => code,
        Err(e) => {
            eprintln!("{e}");
            2
        }
    }
}

// One private, immutable reservation per remote account + run ID. A lost
// acknowledgement can be retried without spawning the same build twice.
// No SSH session or PID is treated as evidence that the actual check finished.
const SCRIPT: &str = r#"
set -eu
umask 077
unset CDPATH
home=$(cd "$HOME" && pwd -P)
root=$(cd "$home/$2" && pwd -P)
[ "$root" = "$home/$2" ] || { echo "unexpected project path" >&2; exit 2; }
dir="$home/.earendel-remote"
[ ! -L "$dir" ] || exit 2
mkdir -p "$dir"
cd "$dir"
id=$3
[ ! -L "$id" ] || exit 2
if [ "$1" = start ] && mkdir "$id" 2>/dev/null; then
  cd "$id"
  printf '%s\n' "$root" > project
  printf '%s\n' "$4" > profile
  nohup sh -c '
    target=$1
    log=$2
    case "$3" in
      python_test) set -- python3 -m unittest discover ;;
      node_test) set -- node --test ;;
      cargo_test) set -- cargo test --offline ;;
      cargo_build) set -- cargo build --offline ;;
      *) exit 2 ;;
    esac
    (cd "$target" && "$@") > "$log/output" 2>&1
    rc=$?
    printf "%s\n" "$rc" > "$log/result.tmp" && mv "$log/result.tmp" "$log/result"
  ' worker "$root" "$PWD" "$4" </dev/null >/dev/null 2>&1 &
  printf '%s\n' "$!" > pid
  echo "started id=$id"
  exit 0
fi
cd "$id" || exit 3
[ "$(cat project)" = "$root" ] || { echo "run belongs to another project" >&2; exit 4; }
profile=$(cat profile)
if [ "$1" = start ]; then
  [ "$profile" = "$4" ] || { echo "run belongs to another profile" >&2; exit 4; }
  echo "existing id=$id"
fi
if [ -f result ]; then
  echo "finished id=$id profile=$profile exit=$(cat result)"
elif [ -f pid ] && kill -0 "$(cat pid)" 2>/dev/null; then
  echo "pending id=$id profile=$profile"
else
  echo "unknown id=$id profile=$profile"
fi
if [ -f output ] && [ ! -L output ]; then
  tail -c 8192 output | LC_ALL=C tr -d '\000-\010\013-\037\177'
fi
"#;
