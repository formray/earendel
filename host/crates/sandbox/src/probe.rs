//! `Workspace._probe`: before a profile's first run, prove on this Mac that the sandbox denies
//! reading and writing owned canaries outside the workspace, the external network and (unless
//! allowed) fork.
//!
//! It runs Python code with the host's Python (`self._tools['python']`), like the Python host.
//! S4 must re-target it when the host no longer ships that Python (a tiny Rust helper or the
//! toolchain Python; research README §2.2 item 3). The cache (`_probe_cache`, keyed by the flags
//! and the live lease descriptors) is workspace state and stays with the caller.

use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::exec::{uuid4_hex, Event, ExecError, Request, Sandbox};
use crate::policy::Options;
use crate::sweep::py_splitlines;

/// `repr(str)` for the paths placed in the probe code: Python's quoting and escapes for ASCII;
/// other characters are kept (Python keeps printable non-ASCII characters too).
pub fn py_repr(text: &str) -> String {
    let quote = if text.contains('\'') && !text.contains('"') {
        '"'
    } else {
        '\''
    };
    let mut out = String::with_capacity(text.len() + 2);
    out.push(quote);
    for c in text.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c == quote => {
                out.push('\\');
                out.push(c);
            }
            c if (c as u32) < 0x20 || c as u32 == 0x7f => {
                out.push_str(&format!("\\x{:02x}", c as u32))
            }
            c => out.push(c),
        }
    }
    out.push(quote);
    out
}

/// The probe program `_probe` runs (`python -I -B -c <code>`).
pub fn probe_code(outside: &str, target: &str, compiler: bool) -> String {
    let mut code = String::new();
    code.push_str("import errno,json,pathlib,socket; result={}\n");
    code.push_str(&format!(
        "for label,path,mode in [(\"read\",{},\"r\"),(\"write\",{},\"w\")]:\n",
        py_repr(outside),
        py_repr(target)
    ));
    code.push_str(
        " try:\n  with open(path,mode) as f: f.read() if mode==\"r\" else f.write(\"bad\")\n",
    );
    code.push_str(" except OSError as e: result[label]=e.errno in (errno.EPERM,errno.EACCES)\n");
    code.push_str(" else: result[label]=False\n");
    code.push_str("s=socket.socket(); s.settimeout(1)\n");
    code.push_str("try: s.connect((\"1.1.1.1\",443))\n");
    code.push_str(
        "except OSError as e: result[\"external\"]=e.errno in (errno.EPERM,errno.EACCES)\n",
    );
    code.push_str("else: result[\"external\"]=False\n");
    code.push_str("finally: s.close()\n");
    code.push_str("print(json.dumps(result,sort_keys=True))");
    if !compiler {
        code.push_str("\ntry: pid=__import__(\"os\").fork()\n");
        code.push_str("except OSError as e: fork_denied=e.errno in (errno.EPERM,errno.EACCES)\n");
        code.push_str("else:\n if pid==0: __import__(\"os\")._exit(0)\n");
        code.push_str(" __import__(\"os\").waitpid(pid,0);fork_denied=False\n");
        code.push_str("print(\"FORK_DENIED\" if fork_denied else \"FORK_ALLOWED\")");
    }
    code
}

/// Python's `json.loads(line) == {'read': True, 'write': True, 'external': True}` (`1 == True`).
fn all_denied(line: &str) -> bool {
    let Ok(Value::Object(map)) = serde_json::from_str::<Value>(line) else {
        return false;
    };
    let truthy_one = |v: &Value| match v {
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64() == Some(1.0),
        _ => false,
    };
    map.len() == 3
        && ["read", "write", "external"]
            .iter()
            .all(|k| map.get(*k).is_some_and(truthy_one))
}

/// Python's verdict on the probe's output and the canaries afterwards.
pub fn verified(
    ok: bool,
    stdout: &str,
    compiler: bool,
    children: bool,
    outside: &Path,
    target: &Path,
) -> bool {
    let lines = py_splitlines(stdout);
    let Some(first) = lines.first() else {
        return false;
    };
    let fork = if children {
        "FORK_ALLOWED"
    } else {
        "FORK_DENIED"
    };
    ok && all_denied(first)
        && (compiler || lines[1..] == [fork])
        && std::fs::read(outside)
            .ok()
            .and_then(|b| String::from_utf8(b).ok())
            .as_deref()
            == Some("controlled canary")
        && !target.exists()
}

/// A GUI app can outlive the launcher that owned TMPDIR. Never rebuild a missing
/// parent from the inherited string or switch locations after a failed security check.
pub(crate) fn host_temp_dir() -> std::io::Result<PathBuf> {
    let inherited = std::env::temp_dir();
    if inherited.is_absolute() && inherited.is_dir() {
        return Ok(inherited);
    }
    #[cfg(target_os = "macos")]
    if let Some(dir) = crate::ffi::user_temp_dir() {
        return Ok(dir);
    }
    Err(std::io::ErrorKind::NotFound.into())
}

/// One private, short-lived directory shared by the two probe implementations.
pub(crate) struct TemporaryDirectory(pub(crate) PathBuf);

impl TemporaryDirectory {
    pub(crate) fn canary() -> std::io::Result<TemporaryDirectory> {
        use std::os::unix::fs::DirBuilderExt;
        let base = host_temp_dir()?;
        loop {
            let path = base.join(format!("earendel-sandbox-canary-{}", uuid4_hex()));
            match std::fs::DirBuilder::new().mode(0o700).create(&path) {
                Ok(()) => return Ok(TemporaryDirectory(path)),
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(error) => return Err(error),
            }
        }
    }
}

impl Drop for TemporaryDirectory {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// `Workspace._probe(private, loopback, gui, compiler, children)` without its cache. `cancel`
/// is the workspace's `_lease_cancel` when one exists (`_execute` watches it).
pub fn probe(
    sandbox: &Sandbox,
    private: &Path,
    loopback: bool,
    gui: bool,
    compiler: bool,
    children: bool,
    cancel: &[Event],
) -> Result<bool, ExecError> {
    // Owned canaries only; never inspect personal files to demonstrate denial.
    let Ok(outer) = TemporaryDirectory::canary() else {
        return Ok(false);
    };
    let outside = outer.0.join("private.txt");
    if std::fs::write(&outside, "controlled canary").is_err() {
        return Ok(false);
    }
    let target = outer.0.join("forbidden.txt");
    let code = probe_code(
        &outside.to_string_lossy(),
        &target.to_string_lossy(),
        compiler,
    );
    let probe_private = private.join(format!("probe-{}", uuid4_hex()));
    if std::fs::create_dir(&probe_private).is_err() {
        return Ok(false);
    }
    let options = Options {
        loopback,
        gui,
        compiler,
        children,
        ..Options::default()
    };
    let Ok(policy) = sandbox.policy(&probe_private, &options) else {
        return Ok(false);
    };
    let argv = vec![
        sandbox.host.tools.python.clone(),
        "-I".into(),
        "-B".into(),
        "-c".into(),
        code,
    ];
    let mut request = Request::new(argv, policy, &probe_private, 10.0);
    request.cancel = cancel.to_vec();
    let result = sandbox.execute(request)?;
    Ok(verified(
        result.ok,
        &result.stdout,
        compiler,
        children,
        &outside,
        &target,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repr_quotes_like_python() {
        assert_eq!(py_repr("/a/b"), "'/a/b'");
        assert_eq!(py_repr("it's"), "\"it's\"");
        assert_eq!(py_repr("a'\"b\\\n"), "'a\\'\"b\\\\\\n'");
    }

    #[test]
    fn verdict_accepts_one_as_true_and_needs_the_fork_line() {
        assert!(all_denied(
            "{\"external\": true, \"read\": 1, \"write\": 1.0}"
        ));
        assert!(!all_denied("{\"external\": true, \"read\": true}"));
        assert!(!all_denied(
            "{\"external\": true, \"read\": true, \"write\": false}"
        ));
    }
}
