//! No sandboxed child inherits a descriptor that is not in `pass_fds`, even while other threads
//! create sockets and pipes concurrently (macOS has no SOCK_CLOEXEC: a descriptor is inheritable
//! between socket() and fcntl(FD_CLOEXEC); measured 119/300 leaks with std::process::Command).
//!
//! 1,000 spawns through `Sandbox::execute` from 4 threads, with 4 more threads opening TCP, UDP
//! and Unix sockets and pipes in a loop; each child lists its open descriptors (fstat over
//! 0..1024) and must report exactly 0, 1, 2 and the passed listener (as 3, `ffi::INHERITED_BASE`).
//! A host descriptor above the child's RLIMIT_NOFILE (fd ≥ 400) must not reach it either.
use std::os::fd::AsRawFd;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;

use earendel_sandbox::exec::{uuid4_hex, Request, Sandbox};
use earendel_sandbox::fsops::Root;
use earendel_sandbox::policy::{Host, Options, Tools};

const SPAWNS: usize = 1000;
const SPAWNERS: usize = 4;

fn churn(stop: Arc<AtomicBool>, made: Arc<AtomicUsize>) {
    while !stop.load(Ordering::Relaxed) {
        let tcp = socket2::Socket::new(socket2::Domain::IPV4, socket2::Type::STREAM, None).unwrap();
        let udp = socket2::Socket::new(socket2::Domain::IPV6, socket2::Type::DGRAM, None).unwrap();
        let pair = std::os::unix::net::UnixStream::pair().unwrap();
        let pipe = rustix::pipe::pipe().unwrap();
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        made.fetch_add(6, Ordering::Relaxed);
        drop((tcp, udp, pair, pipe, listener));
    }
}

#[test]
fn no_child_inherits_a_descriptor_outside_pass_fds() {
    let temp = std::env::temp_dir().join(format!("earendel-fd-leak-{}", &uuid4_hex()[..12]));
    std::fs::create_dir(&temp).unwrap();
    let root = Root::create(&temp.canonicalize().unwrap().join("project")).unwrap();
    for directory in [".earendel", ".earendel-tmp", "build"] {
        root.mkdir(directory).unwrap();
    }
    let python = std::fs::canonicalize("/opt/homebrew/bin/python3")
        .or_else(|_| std::fs::canonicalize("/usr/bin/python3"))
        .unwrap();
    let tools = Tools {
        python: python.to_string_lossy().into_owned(),
        sandbox_exec: Some("/usr/bin/sandbox-exec".into()),
        ..Tools::default()
    };
    let sandbox = Arc::new(Sandbox {
        host: Host {
            root: root.path().to_string_lossy().into_owned(),
            tools,
            lease_ports: vec![],
        },
        root,
        sdk: None,
        arm64: cfg!(target_arch = "aarch64"),
    });

    // The passed descriptor: a listener, close-on-exec like every host socket.
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let passed = listener.as_raw_fd();
    // A host descriptor far above the child's 256-descriptor limit.
    let high = rustix::io::fcntl_dupfd_cloexec(&listener, 400).unwrap();
    assert!(high.as_raw_fd() >= 400);

    let stop = Arc::new(AtomicBool::new(false));
    let made = Arc::new(AtomicUsize::new(0));
    let churners: Vec<_> = (0..4)
        .map(|_| {
            let (stop, made) = (stop.clone(), made.clone());
            std::thread::spawn(move || churn(stop, made))
        })
        .collect();
    let expected = format!("0,1,2,{}", earendel_sandbox::ffi::INHERITED_BASE);
    let code = "import os\nopen_fds=[]\nfor fd in range(1024):\n try: os.fstat(fd)\n except OSError: continue\n open_fds.append(str(fd))\nprint(','.join(open_fds))";
    let leaks = Arc::new(AtomicUsize::new(0));
    let spawners: Vec<_> = (0..SPAWNERS)
        .map(|_| {
            let (sandbox, leaks, expected) = (sandbox.clone(), leaks.clone(), expected.clone());
            std::thread::spawn(move || {
                let mut runs = 0;
                for _ in 0..SPAWNS / SPAWNERS {
                    let private = sandbox.root.path().join(".earendel-tmp").join(uuid4_hex());
                    std::fs::create_dir(&private).unwrap();
                    let policy = sandbox.policy(&private, &Options::default()).unwrap();
                    let argv = vec![
                        sandbox.host.tools.python.clone(),
                        "-I".into(),
                        "-S".into(),
                        "-B".into(),
                        "-c".into(),
                        code.into(),
                    ];
                    let mut request = Request::new(argv, policy, &private, 30.0);
                    request.inherited_fds = vec![passed];
                    let result = sandbox.execute(request).unwrap();
                    assert!(
                        result.ok,
                        "{result:?} cause {:?}",
                        earendel_sandbox::exec::unavailable_cause()
                    );
                    if result.stdout.trim() != expected {
                        leaks.fetch_add(1, Ordering::Relaxed);
                        eprintln!("leak: {} (expected {expected})", result.stdout.trim());
                    }
                    std::fs::remove_dir_all(&private).unwrap();
                    runs += 1;
                }
                runs
            })
        })
        .collect();
    let runs: usize = spawners.into_iter().map(|t| t.join().unwrap()).sum();
    stop.store(true, Ordering::Relaxed);
    for churner in churners {
        churner.join().unwrap();
    }
    eprintln!(
        "spawns {runs}, descriptors created concurrently {}, leaks {}",
        made.load(Ordering::Relaxed),
        leaks.load(Ordering::Relaxed)
    );
    assert_eq!(runs, SPAWNS);
    assert_eq!(leaks.load(Ordering::Relaxed), 0);
    assert!(made.load(Ordering::Relaxed) > 10_000);
    drop(high);
    // The passed listener is still open in the host after the runs.
    assert!(rustix::io::fcntl_getfd(&listener).is_ok());
    let _ = std::fs::remove_dir_all(&temp);
}
