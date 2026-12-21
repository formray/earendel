//! The only module with `unsafe` code: libSystem calls Python makes through `ctypes`, and the
//! spawn `_execute` gets from `_posixsubprocess`.
//!
//! Each function copies what it needs out of kernel/libc memory into owned Rust values before
//! returning; parsing happens in safe code (`ports::local_addresses`, `sweep`).

use std::ffi::{c_char, c_int, c_void, CStr, CString};
use std::io;
use std::os::fd::{AsRawFd, BorrowedFd, OwnedFd, RawFd};

/// Darwin's per-user temporary directory, independent of the launcher's TMPDIR.
#[cfg(target_os = "macos")]
pub(crate) fn user_temp_dir() -> Option<std::path::PathBuf> {
    use std::os::unix::ffi::OsStrExt;
    let mut buf = [0u8; libc::PATH_MAX as usize];
    // SAFETY: confstr writes at most buf.len() bytes to the supplied buffer.
    // Its result includes the NUL and may exceed the capacity if truncated.
    let n = unsafe {
        libc::confstr(libc::_CS_DARWIN_USER_TEMP_DIR, buf.as_mut_ptr().cast(), buf.len())
    };
    let path = CStr::from_bytes_with_nul(buf.get(..n)?).ok()?;
    let dir = std::path::PathBuf::from(std::ffi::OsStr::from_bytes(path.to_bytes()));
    (dir.is_absolute() && dir.is_dir()).then_some(dir)
}

/// One `struct ifaddrs` entry with an address: its `sa_family` and the first `sa_len` bytes of
/// its `sockaddr` (macOS embeds a link-local IPv6 scope in bytes 2-3 of the address, KAME).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RawInterfaceAddress {
    pub family: u8,
    pub sockaddr: Vec<u8>,
}

/// `getifaddrs(3)`; every entry whose `ifa_addr` is not NULL, in list order.
/// Errors are the `errno` of a failed `getifaddrs` (Python raises `OSError` then).
pub fn getifaddrs() -> Result<Vec<RawInterfaceAddress>, std::io::Error> {
    let mut head: *mut libc::ifaddrs = std::ptr::null_mut();
    // SAFETY: `head` is a valid out-pointer; on success libc owns a list we free below exactly once.
    if unsafe { libc::getifaddrs(&mut head) } != 0 {
        return Err(std::io::Error::last_os_error());
    }
    let mut found = Vec::new();
    let mut node = head;
    while !node.is_null() {
        // SAFETY: `node` is a non-NULL element of the list returned by getifaddrs and not yet freed.
        let item = unsafe { &*node };
        if !item.ifa_addr.is_null() {
            // SAFETY: a non-NULL `ifa_addr` points to a sockaddr whose first two bytes are `sa_len`
            // and `sa_family` (BSD layout), valid until freeifaddrs.
            let (length, family) =
                unsafe { ((*item.ifa_addr).sa_len as usize, (*item.ifa_addr).sa_family) };
            // SAFETY: the kernel guarantees `sa_len` readable bytes at `ifa_addr` (`ctypes.string_at`
            // reads the same span in Python); copied before the list is freed.
            let bytes =
                unsafe { std::slice::from_raw_parts(item.ifa_addr as *const u8, length) }.to_vec();
            found.push(RawInterfaceAddress {
                family,
                sockaddr: bytes,
            });
        }
        node = item.ifa_next;
    }
    // SAFETY: `head` came from a successful getifaddrs and is freed once; no reference into it survives.
    unsafe { libc::freeifaddrs(head) };
    Ok(found)
}

// ---------------------------------------------------------------------------------------------
// Process inspection for the leftover sweep (`_sandboxed`, `_program_path`, `_working_directories`).

extern "C" {
    /// libsystem_sandbox, re-exported by libSystem: `int sandbox_check(pid_t, const char *op,
    /// enum sandbox_filter_type, ...)`. Python calls it through ctypes with exactly three arguments.
    fn sandbox_check(pid: libc::pid_t, operation: *const c_char, filter: c_int, ...) -> c_int;
}

/// `_sandboxed(pid)`: True only for a process inside a macOS sandbox (`sandbox_check(pid, NULL, 0) == 1`).
pub fn sandboxed(pid: i32) -> bool {
    // SAFETY: a NULL operation with filter type 0 (SANDBOX_FILTER_NONE) asks only "is this pid
    // sandboxed"; no variadic argument is read for that filter type. No memory is passed.
    unsafe { sandbox_check(pid, std::ptr::null(), 0) == 1 }
}

/// `SANDBOX_FILTER_GLOBAL_NAME`: the variadic argument is a Mach global service name.
const SANDBOX_FILTER_GLOBAL_NAME: c_int = 2;

/// D10 (M1): may `pid`'s sandbox look up the Mach service `name`? `Some(true)` allowed,
/// `Some(false)` denied, None when the check fails (no such process, unreadable). An unsandboxed
/// process is allowed everything; callers combine this with [`sandboxed`]. Measured on macOS 27
/// (2026-10-25): a name-filter query needs no existing service (a path-filter query answers
/// "denied" for a path that does not exist, even for unsandboxed processes, so a path marker
/// cannot be used).
pub fn sandbox_allows_lookup(pid: i32, name: &str) -> Option<bool> {
    let name = std::ffi::CString::new(name).ok()?;
    // SAFETY: both strings are live NUL-terminated buffers for the duration of the call; with
    // SANDBOX_FILTER_GLOBAL_NAME libsandbox reads exactly one variadic `const char *`, which is
    // passed (variadic, as the real prototype requires on arm64).
    let answer = unsafe {
        sandbox_check(
            pid,
            c"mach-lookup".as_ptr(),
            SANDBOX_FILTER_GLOBAL_NAME,
            name.as_ptr(),
        )
    };
    match answer {
        0 => Some(true),
        1 => Some(false),
        _ => None,
    }
}

/// The pids libproc lists in process group `pgid` (`proc_listpgrppids`), or None on failure.
pub fn group_members(pgid: i32) -> Option<Vec<i32>> {
    let mut pids = vec![0 as c_int; 512];
    let bytes = (pids.len() * std::mem::size_of::<c_int>()) as c_int;
    // SAFETY: `pids` is a live, writable buffer of exactly `bytes` bytes.
    let written =
        unsafe { libc::proc_listpgrppids(pgid, pids.as_mut_ptr().cast::<c_void>(), bytes) };
    if written < 0 {
        return None;
    }
    pids.truncate((written as usize / std::mem::size_of::<c_int>()).min(pids.len()));
    pids.retain(|pid| *pid > 0);
    Some(pids)
}

/// What the processes of a run are doing, for the idle stop: their pids and the CPU time (user +
/// system, in the kernel's units) they have used, from `proc_pidinfo(PROC_PIDTASKALLINFO)` over this
/// user's processes. A run's processes are those of process group `pgid` and, with `marker`, the
/// sandboxed ones its policy marks (a worker that left the group into a new session is still the
/// run's work). `proc_listpgrppids` lists no member of a sandboxed run's group (measured 2026-11-29).
/// Two samples differ when one of them computed, or a process started or ended. None when the
/// processes cannot be listed.
pub fn group_activity(pgid: i32, marker: Option<&str>) -> Option<(Vec<i32>, u64)> {
    // SAFETY: getuid has no preconditions.
    let uid = unsafe { libc::getuid() };
    let control = marker.map(|_| format!("{}control-{}", crate::policy::RUN_MARKER_PREFIX, crate::exec::uuid4_hex()));
    let mut pids = Vec::new();
    let mut cpu: u64 = 0;
    for pid in list_user_pids(uid)? {
        if pid <= 0 {
            continue;
        }
        let mut info: libc::proc_taskallinfo = unsafe { std::mem::zeroed() };
        let size = std::mem::size_of::<libc::proc_taskallinfo>() as c_int;
        // SAFETY: `info` is a live, writable proc_taskallinfo of exactly `size` bytes.
        let got = unsafe { libc::proc_pidinfo(pid, libc::PROC_PIDTASKALLINFO, 0, (&mut info as *mut libc::proc_taskallinfo).cast::<c_void>(), size) };
        if got != size {
            continue;
        }
        let in_group = info.pbsd.pbi_pgid as i32 == pgid;
        let marked = !in_group
            && marker.zip(control.as_deref()).is_some_and(|(m, c)| sandboxed(pid) && sandbox_allows_lookup(pid, m) == Some(true) && sandbox_allows_lookup(pid, c) == Some(false));
        if in_group || marked {
            pids.push(pid);
            cpu = cpu.wrapping_add(info.ptinfo.pti_total_user).wrapping_add(info.ptinfo.pti_total_system);
        }
    }
    pids.sort_unstable();
    Some((pids, cpu))
}

/// `PROC_PIDPATHINFO_MAXSIZE`
const PATH_MAX_SIZE: usize = 4096;

/// `_program_path(pid)` before decoding: the bytes `proc_pidpath` wrote, or None.
pub fn program_path(pid: i32) -> Option<Vec<u8>> {
    let mut buffer = vec![0u8; PATH_MAX_SIZE];
    // SAFETY: `buffer` is a live, writable allocation of exactly PATH_MAX_SIZE bytes, the size passed.
    let size = unsafe {
        libc::proc_pidpath(
            pid,
            buffer.as_mut_ptr().cast::<c_void>(),
            PATH_MAX_SIZE as u32,
        )
    };
    if size <= 0 {
        return None;
    }
    buffer.truncate((size as usize).min(PATH_MAX_SIZE));
    Some(buffer)
}

/// `PROC_UID_ONLY`
const PROC_UID_ONLY: u32 = 4;

/// `proc_listpids(PROC_UID_ONLY, uid, ...)` sized like Python: the count the first call reports
/// plus 256 slots. None when either call fails or reports nothing (Python then returns None).
pub fn list_user_pids(uid: u32) -> Option<Vec<i32>> {
    let int = std::mem::size_of::<c_int>();
    // SAFETY: a NULL buffer with size 0 only asks for the needed byte count.
    let size = unsafe { libc::proc_listpids(PROC_UID_ONLY, uid, std::ptr::null_mut(), 0) };
    if size <= 0 {
        return None;
    }
    let mut pids = vec![0 as c_int; size as usize / int + 256];
    let bytes = (pids.len() * int) as c_int;
    // SAFETY: `pids` is a live, writable buffer of `bytes` bytes; the kernel writes at most that.
    let written = unsafe {
        libc::proc_listpids(
            PROC_UID_ONLY,
            uid,
            pids.as_mut_ptr().cast::<c_void>(),
            bytes,
        )
    };
    let count = written / int as c_int;
    if count <= 0 {
        return None;
    }
    pids.truncate((count as usize).min(pids.len()));
    Some(pids)
}

/// The current directory of `pid` from `proc_pidinfo(PROC_PIDVNODEPATHINFO)`, as the bytes before
/// the first NUL of `pvi_cdir.vip_path`; None unless the call returns the whole structure.
pub fn current_directory(pid: i32) -> Option<Vec<u8>> {
    let size = std::mem::size_of::<libc::proc_vnodepathinfo>();
    // SAFETY: proc_vnodepathinfo is plain old data (integers and char arrays); all-zero is valid.
    let mut info: libc::proc_vnodepathinfo = unsafe { std::mem::zeroed() };
    // SAFETY: `info` is a live, writable structure of exactly `size` bytes, the size passed.
    let written = unsafe {
        libc::proc_pidinfo(
            pid,
            libc::PROC_PIDVNODEPATHINFO,
            0,
            (&mut info as *mut libc::proc_vnodepathinfo).cast::<c_void>(),
            size as c_int,
        )
    };
    if written != size as c_int {
        return None;
    }
    // `vip_path` is declared as [[c_char; 32]; 32] (MAXPATHLEN = 1024 contiguous bytes).
    let path: Vec<u8> = info
        .pvi_cdir
        .vip_path
        .iter()
        .flatten()
        .map(|c| *c as u8)
        .collect();
    let end = path.iter().position(|b| *b == 0).unwrap_or(path.len());
    Some(path[..end].to_vec())
}

// ---------------------------------------------------------------------------------------------
// Spawning (`asyncio.create_subprocess_exec(..., start_new_session=True, preexec_fn=limits,
// pass_fds=...)` and `subprocess.run` for lsof/ps).

/// `POSIX_SPAWN_SETSID` (sys/spawn.h, macOS 10.15+; not in the libc crate).
const POSIX_SPAWN_SETSID: c_int = 0x0400;

/// The four limits of `_execute`'s `preexec_fn`, soft = hard, applied in its order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    pub core: u64,
    pub file_size: u64,
    pub open_files: u64,
    pub cpu_seconds: u64,
}

/// Where the child's standard input comes from.
#[derive(Debug, Clone, Copy)]
pub enum Stdin<'a> {
    /// `subprocess.DEVNULL`: `/dev/null` opened `O_RDWR`.
    DevNull,
    Fd(BorrowedFd<'a>),
}

/// One spawn. Every descriptor of the host is closed in the child except 0, 1, 2 (from the file
/// actions) and `inherit` (as 3, 4, …, [`INHERITED_BASE`]): `POSIX_SPAWN_CLOEXEC_DEFAULT`, so a descriptor another
/// thread creates concurrently, before it can set `FD_CLOEXEC`, never reaches the child.
pub struct Spawn<'a> {
    pub path: &'a CStr,
    pub argv: &'a [CString],
    pub envp: &'a [CString],
    pub cwd: Option<&'a CStr>,
    pub stdin: Stdin<'a>,
    pub stdout: BorrowedFd<'a>,
    pub stderr: BorrowedFd<'a>,
    pub inherit: &'a [RawFd],
    /// `start_new_session=True` (setsid in the child).
    pub new_session: bool,
    /// `preexec_fn=limits`. With limits the host forks, the child sets them and replaces itself
    /// with `posix_spawn(POSIX_SPAWN_SETEXEC)`; posix_spawn has no rlimit attribute.
    pub limits: Option<Limits>,
}

fn check(code: c_int) -> io::Result<()> {
    if code == 0 {
        Ok(())
    } else {
        Err(io::Error::from_raw_os_error(code))
    }
}

struct Attributes(libc::posix_spawnattr_t);

impl Drop for Attributes {
    fn drop(&mut self) {
        // SAFETY: initialised by posix_spawnattr_init in `prepare` and destroyed exactly once here.
        unsafe { libc::posix_spawnattr_destroy(&mut self.0) };
    }
}

struct Actions(libc::posix_spawn_file_actions_t);

impl Drop for Actions {
    fn drop(&mut self) {
        // SAFETY: initialised by posix_spawn_file_actions_init in `prepare`, destroyed once here.
        unsafe { libc::posix_spawn_file_actions_destroy(&mut self.0) };
    }
}

/// The number the first of `Spawn::inherit` has in the child; the next ones follow (3, 4, …).
/// A child's descriptor limit is 256 (`exec`): macOS refuses to watch a descriptor at or above
/// the soft RLIMIT_NOFILE with kqueue (EINVAL), so a descriptor passed with its host number, which
/// in a busy host is easily above 255, could be listened on but never woke the child's event loop.
pub const INHERITED_BASE: RawFd = 3;

/// Copies of the descriptors to pass, numbered at or above `INHERITED_BASE + count` so that no
/// copy is a dup2 target of the file actions (0, 1, 2 and the inherited range): the actions can
/// then place them in any order without one overwriting another's source. Close-on-exec, like
/// every host descriptor; they close when the spawn returns.
fn stage_inherited(inherit: &[RawFd]) -> io::Result<Vec<OwnedFd>> {
    let above = INHERITED_BASE + inherit.len() as RawFd;
    inherit
        .iter()
        .map(|fd| {
            // SAFETY: the caller passes descriptors it keeps open for the whole spawn.
            let fd = unsafe { BorrowedFd::borrow_raw(*fd) };
            Ok(rustix::io::fcntl_dupfd_cloexec(fd, above)?)
        })
        .collect()
}

/// Attributes and file actions, all allocated in the parent before any fork.
fn prepare(spec: &Spawn<'_>, staged: &[OwnedFd], exec_in_place: bool) -> io::Result<(Attributes, Actions)> {
    let mut attributes = Attributes(std::ptr::null_mut());
    // SAFETY: `attributes.0` is a valid out-pointer; on success it owns an allocation freed by Drop.
    check(unsafe { libc::posix_spawnattr_init(&mut attributes.0) })?;
    let mut flags = libc::POSIX_SPAWN_CLOEXEC_DEFAULT
        | libc::POSIX_SPAWN_SETSIGDEF
        | libc::POSIX_SPAWN_SETSIGMASK;
    if exec_in_place {
        flags |= libc::POSIX_SPAWN_SETEXEC;
    }
    if spec.new_session {
        flags |= POSIX_SPAWN_SETSID;
    }
    // SAFETY: sigset_t is an integer mask on macOS; the zeroed value is then initialised by
    // sigemptyset, and both sets are only read by the setters below (which copy them).
    unsafe {
        let mut defaults: libc::sigset_t = std::mem::zeroed();
        libc::sigemptyset(&mut defaults);
        // subprocess restore_signals=True: Python resets SIGPIPE and SIGXFSZ (it ignores both) to
        // SIG_DFL in the child. A Rust host ignores SIGPIPE too.
        libc::sigaddset(&mut defaults, libc::SIGPIPE);
        libc::sigaddset(&mut defaults, libc::SIGXFSZ);
        check(libc::posix_spawnattr_setsigdefault(
            &mut attributes.0,
            &defaults,
        ))?;
        let mut mask: libc::sigset_t = std::mem::zeroed();
        libc::sigemptyset(&mut mask);
        check(libc::posix_spawnattr_setsigmask(&mut attributes.0, &mask))?;
        check(libc::posix_spawnattr_setflags(
            &mut attributes.0,
            flags as libc::c_short,
        ))?;
    }
    let mut actions = Actions(std::ptr::null_mut());
    // SAFETY: valid out-pointer; on success Drop frees it.
    check(unsafe { libc::posix_spawn_file_actions_init(&mut actions.0) })?;
    // SAFETY: every call receives the initialised actions object and descriptor numbers or a
    // NUL-terminated path that outlive this function's caller (the actions copy the path).
    unsafe {
        match spec.stdin {
            Stdin::DevNull => check(libc::posix_spawn_file_actions_addopen(
                &mut actions.0,
                0,
                c"/dev/null".as_ptr(),
                libc::O_RDWR,
                0,
            ))?,
            Stdin::Fd(fd) => check(libc::posix_spawn_file_actions_adddup2(
                &mut actions.0,
                fd.as_raw_fd(),
                0,
            ))?,
        }
        check(libc::posix_spawn_file_actions_adddup2(
            &mut actions.0,
            spec.stdout.as_raw_fd(),
            1,
        ))?;
        check(libc::posix_spawn_file_actions_adddup2(
            &mut actions.0,
            spec.stderr.as_raw_fd(),
            2,
        ))?;
        // After 0, 1 and 2: a standard stream's source may sit in the inherited range.
        for (index, fd) in staged.iter().enumerate() {
            check(libc::posix_spawn_file_actions_adddup2(
                &mut actions.0,
                fd.as_raw_fd(),
                INHERITED_BASE + index as RawFd,
            ))?;
        }
        if let Some(cwd) = spec.cwd {
            check(libc::posix_spawn_file_actions_addchdir_np(
                &mut actions.0,
                cwd.as_ptr(),
            ))?;
        }
    }
    Ok((attributes, actions))
}

fn pointers(strings: &[CString]) -> Vec<*mut c_char> {
    strings
        .iter()
        .map(|s| s.as_ptr() as *mut c_char)
        .chain(std::iter::once(std::ptr::null_mut()))
        .collect()
}

/// Start `spec` and return the child's pid. Errors are the spawn's `errno` (the parent sees the
/// child's setrlimit/exec failure through a close-on-exec pipe, like `_posixsubprocess`).
pub fn spawn(spec: &Spawn<'_>) -> io::Result<i32> {
    let argv = pointers(spec.argv);
    let envp = pointers(spec.envp);
    let Some(limits) = spec.limits else {
        let staged = stage_inherited(spec.inherit)?;
        let (attributes, actions) = prepare(spec, &staged, false)?;
        let mut pid: libc::pid_t = 0;
        // SAFETY: path, argv and envp are NUL-terminated and NULL-terminated arrays that live for
        // the call; attributes and actions are initialised.
        check(unsafe {
            libc::posix_spawn(
                &mut pid,
                spec.path.as_ptr(),
                &actions.0,
                &attributes.0,
                argv.as_ptr(),
                envp.as_ptr(),
            )
        })?;
        return Ok(pid);
    };
    let staged = stage_inherited(spec.inherit)?;
    let (attributes, actions) = prepare(spec, &staged, true)?;
    let (reader, pipe_writer) = rustix::pipe::pipe()?;
    rustix::io::fcntl_setfd(&reader, rustix::io::FdFlags::CLOEXEC)?;
    // Above the inherited range too: the file actions run in the child before the exec, and a
    // failed exec still reports through this descriptor.
    let writer = rustix::io::fcntl_dupfd_cloexec(&pipe_writer, INHERITED_BASE + staged.len() as RawFd)?;
    drop(pipe_writer);
    let resources = [
        (libc::RLIMIT_CORE, limits.core),
        (libc::RLIMIT_FSIZE, limits.file_size),
        (libc::RLIMIT_NOFILE, limits.open_files),
        (libc::RLIMIT_CPU, limits.cpu_seconds),
    ];
    let error_fd = writer.as_raw_fd();
    // Measured: with POSIX_SPAWN_SETEXEC the kernel closes FD_CLOEXEC descriptors before the file
    // actions run, so dup2/inherit of a close-on-exec source fails with EBADF. The child clears
    // the flag on exactly those sources; POSIX_SPAWN_CLOEXEC_DEFAULT still closes every
    // descriptor that is not a dup2 target or inherited.
    let mut sources: Vec<RawFd> = vec![spec.stdout.as_raw_fd(), spec.stderr.as_raw_fd()];
    if let Stdin::Fd(fd) = spec.stdin {
        sources.push(fd.as_raw_fd());
    }
    sources.extend(staged.iter().map(|fd| fd.as_raw_fd()));
    // SAFETY: fork in a multithreaded process. Between fork and exec the child calls only
    // async-signal-safe functions on memory prepared before the fork: fcntl, setrlimit, posix_spawn with
    // POSIX_SPAWN_SETEXEC (a direct __posix_spawn system call on prepared attributes, no
    // allocation), write and _exit. It never returns into Rust code, never unwinds, never locks.
    let pid = unsafe { libc::fork() };
    if pid < 0 {
        return Err(io::Error::last_os_error());
    }
    if pid == 0 {
        // SAFETY: see above; this branch runs only in the child and ends in exec or _exit.
        unsafe {
            let fail = |code: c_int| -> ! {
                let bytes = code.to_ne_bytes();
                libc::write(error_fd, bytes.as_ptr().cast::<c_void>(), bytes.len());
                libc::_exit(127)
            };
            for fd in &sources {
                if libc::fcntl(*fd, libc::F_SETFD, 0) == -1 {
                    fail(*libc::__error());
                }
            }
            for (resource, value) in resources {
                let limit = libc::rlimit {
                    rlim_cur: value,
                    rlim_max: value,
                };
                if libc::setrlimit(resource, &limit) != 0 {
                    fail(*libc::__error());
                }
            }
            let mut ignored: libc::pid_t = 0;
            let code = libc::posix_spawn(
                &mut ignored,
                spec.path.as_ptr(),
                &actions.0,
                &attributes.0,
                argv.as_ptr(),
                envp.as_ptr(),
            );
            fail(if code == 0 { libc::EINVAL } else { code });
        }
    }
    drop(writer);
    let mut bytes = [0u8; 4];
    let mut got = 0;
    while got < bytes.len() {
        match rustix::io::read(&reader, &mut bytes[got..]) {
            Ok(0) => break,
            Ok(n) => got += n,
            Err(rustix::io::Errno::INTR) => continue,
            Err(error) => return Err(error.into()),
        }
    }
    if got == 0 {
        return Ok(pid);
    }
    // The child failed before exec: reap it, report its errno.
    let code = if got == bytes.len() {
        c_int::from_ne_bytes(bytes)
    } else {
        libc::EIO
    };
    if let Some(child) = rustix::process::Pid::from_raw(pid) {
        while let Err(rustix::io::Errno::INTR) =
            rustix::process::waitpid(Some(child), rustix::process::WaitOptions::empty())
        {}
    }
    Err(io::Error::from_raw_os_error(code))
}

/// `F_SETNOSIGPIPE`: a write to this pipe after the reader is gone returns EPIPE instead of
/// raising SIGPIPE in the host (Python ignores SIGPIPE process-wide).
pub fn no_sigpipe(fd: BorrowedFd<'_>) -> io::Result<()> {
    // SAFETY: fcntl on a borrowed, open descriptor with an integer argument; no memory is passed.
    if unsafe { libc::fcntl(fd.as_raw_fd(), libc::F_SETNOSIGPIPE, 1) } == -1 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

/// The home directory of the password entry of this user (`pwd.getpwuid(os.getuid()).pw_dir`),
/// Python's `expanduser` fallback when `HOME` is unset.
pub fn password_home() -> Option<String> {
    let mut entry: libc::passwd = unsafe_zeroed_passwd();
    let mut buffer = vec![0 as c_char; 16 * 1024];
    let mut found: *mut libc::passwd = std::ptr::null_mut();
    // SAFETY: entry, buffer and found are valid for the call; buffer outlives the read of pw_dir.
    let code = unsafe {
        libc::getpwuid_r(
            libc::getuid(),
            &mut entry,
            buffer.as_mut_ptr(),
            buffer.len(),
            &mut found,
        )
    };
    if code != 0 || found.is_null() || entry.pw_dir.is_null() {
        return None;
    }
    // SAFETY: pw_dir points into `buffer`, NUL-terminated by getpwuid_r.
    Some(
        unsafe { CStr::from_ptr(entry.pw_dir) }
            .to_string_lossy()
            .into_owned(),
    )
}

fn unsafe_zeroed_passwd() -> libc::passwd {
    // SAFETY: `passwd` is a plain C struct of pointers and integers; all-zero is a valid value.
    unsafe { std::mem::zeroed() }
}

// ---------------------------------------------------------------------------------------------
// zlib (the system /usr/lib/libz.1.dylib, 1.2.12: the library both CPython 3.12.14 in the app
// and Homebrew's 3.15 link, so `zipfile`'s deflate bytes are reproduced exactly)

#[repr(C)]
struct ZStream {
    next_in: *const u8,
    avail_in: u32,
    total_in: libc::c_ulong,
    next_out: *mut u8,
    avail_out: u32,
    total_out: libc::c_ulong,
    msg: *const c_char,
    state: *mut c_void,
    zalloc: *const c_void,
    zfree: *const c_void,
    opaque: *mut c_void,
    data_type: c_int,
    adler: libc::c_ulong,
    reserved: libc::c_ulong,
}

#[link(name = "z")]
extern "C" {
    fn compressBound(source_len: libc::c_ulong) -> libc::c_ulong;
    fn zlibVersion() -> *const c_char;
    fn deflateInit2_(
        strm: *mut ZStream,
        level: c_int,
        method: c_int,
        window_bits: c_int,
        mem_level: c_int,
        strategy: c_int,
        version: *const c_char,
        stream_size: c_int,
    ) -> c_int;
    fn deflate(strm: *mut ZStream, flush: c_int) -> c_int;
    fn deflateEnd(strm: *mut ZStream) -> c_int;
}

/// Worst-case compressed length at the zlib defaults used for ZIP members below.
pub fn deflate_bound(bytes: usize) -> usize {
    // SAFETY: compressBound is a pure calculation on a byte count; it takes no pointers.
    unsafe { compressBound(bytes as libc::c_ulong) as usize }
}

const Z_NO_FLUSH: c_int = 0;
const Z_FINISH: c_int = 4;
const Z_OK: c_int = 0;
const Z_STREAM_END: c_int = 1;
const Z_BUF_ERROR: c_int = -5;

/// `zlib.compressobj(zlib.Z_DEFAULT_COMPRESSION, zlib.DEFLATED, -15)` then `.compress(data)` and
/// `.flush()`: what `zipfile` writes for a `ZIP_DEFLATED` member (memLevel 8, default strategy).
pub fn raw_deflate(data: &[u8]) -> io::Result<Vec<u8>> {
    let mut stream = ZStream {
        next_in: std::ptr::null(),
        avail_in: 0,
        total_in: 0,
        next_out: std::ptr::null_mut(),
        avail_out: 0,
        total_out: 0,
        msg: std::ptr::null(),
        state: std::ptr::null_mut(),
        zalloc: std::ptr::null(),
        zfree: std::ptr::null(),
        opaque: std::ptr::null_mut(),
        data_type: 0,
        adler: 0,
        reserved: 0,
    };
    // SAFETY: stream is a zeroed z_stream (default allocators); the version string is libz's own.
    let code = unsafe {
        deflateInit2_(
            &mut stream,
            -1,
            8,
            -15,
            8,
            0,
            zlibVersion(),
            std::mem::size_of::<ZStream>() as c_int,
        )
    };
    if code != Z_OK {
        return Err(io::Error::other("deflateInit2"));
    }
    let mut output: Vec<u8> = Vec::new();
    let mut chunk = vec![0u8; 64 * 1024];
    let mut run = |stream: &mut ZStream, input: &[u8], flush: c_int| -> io::Result<()> {
        // Python feeds at most UINT_MAX bytes per call; members here are below 64 MiB.
        stream.next_in = input.as_ptr();
        stream.avail_in =
            u32::try_from(input.len()).map_err(|_| io::Error::other("input too large"))?;
        loop {
            stream.next_out = chunk.as_mut_ptr();
            stream.avail_out = chunk.len() as u32;
            // SAFETY: next_in/avail_in describe `input`, next_out/avail_out describe `chunk`;
            // both outlive the call. The stream was initialised by deflateInit2_.
            let code = unsafe { deflate(stream, flush) };
            let produced = chunk.len() - stream.avail_out as usize;
            output.extend_from_slice(&chunk[..produced]);
            match code {
                Z_STREAM_END => return Ok(()),
                Z_OK | Z_BUF_ERROR if stream.avail_out != 0 && flush == Z_NO_FLUSH => return Ok(()),
                Z_OK | Z_BUF_ERROR => {
                    if stream.avail_out != 0 && code == Z_BUF_ERROR {
                        return Err(io::Error::other("deflate"));
                    }
                }
                _ => return Err(io::Error::other("deflate")),
            }
        }
    };
    let result = run(&mut stream, data, Z_NO_FLUSH).and_then(|()| run(&mut stream, &[], Z_FINISH));
    // SAFETY: the stream was initialised by deflateInit2_ and is ended exactly once.
    unsafe { deflateEnd(&mut stream) };
    result.map(|()| output)
}

/// `clonefile(2)`: a copy-on-write clone of `src` at `dst` (a new name), sharing its data blocks
/// until either side is written; a directory is cloned with everything below it. Links are never
/// followed (`CLONE_NOFOLLOW`: a link is cloned as a link) and the clone belongs to the caller
/// (`CLONE_NOOWNERCOPY`). `ENOTSUP` where the volume cannot clone (not APFS) and off macOS,
/// `EXDEV` across volumes: the caller copies instead ([`crate::snapshot`]).
pub fn clonefile(src: &std::path::Path, dst: &std::path::Path) -> io::Result<()> {
    #[cfg(target_os = "macos")]
    {
        use std::os::unix::ffi::OsStrExt;
        const CLONE_NOFOLLOW: u32 = 0x0001;
        const CLONE_NOOWNERCOPY: u32 = 0x0002;
        let src = CString::new(src.as_os_str().as_bytes()).map_err(|_| io::Error::from_raw_os_error(libc::EINVAL))?;
        let dst = CString::new(dst.as_os_str().as_bytes()).map_err(|_| io::Error::from_raw_os_error(libc::EINVAL))?;
        // SAFETY: both are NUL-terminated strings that outlive the call; clonefile reads them only.
        if unsafe { libc::clonefile(src.as_ptr(), dst.as_ptr(), CLONE_NOFOLLOW | CLONE_NOOWNERCOPY) } != 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (src, dst);
        Err(io::Error::from_raw_os_error(libc::ENOTSUP))
    }
}

/// `fclonefileat(2)`: a copy-on-write clone of the open file `src` as `name` in the directory
/// `dir`, both reached by descriptor (no path is resolved again: the D10 rule of [`crate::fsops`]).
/// The same flags and errors as [`clonefile`]; `EEXIST` when `name` exists.
pub fn fclonefileat(src: BorrowedFd<'_>, dir: BorrowedFd<'_>, name: &str) -> io::Result<()> {
    #[cfg(target_os = "macos")]
    {
        const CLONE_NOFOLLOW: u32 = 0x0001;
        const CLONE_NOOWNERCOPY: u32 = 0x0002;
        let name = CString::new(name).map_err(|_| io::Error::from_raw_os_error(libc::EINVAL))?;
        // SAFETY: both descriptors are open for the call's duration (borrowed); `name` is a
        // NUL-terminated string that outlives it.
        if unsafe { libc::fclonefileat(src.as_raw_fd(), dir.as_raw_fd(), name.as_ptr(), CLONE_NOFOLLOW | CLONE_NOOWNERCOPY) } != 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (src, dir, name);
        Err(io::Error::from_raw_os_error(libc::ENOTSUP))
    }
}

/// `clonefileat(2)`: [`clonefile`] of `name` in the directory `src_dir` as `name` in `dst_dir`,
/// both directories reached by descriptor. A directory is cloned with everything below it, a link
/// as a link.
pub fn clonefileat(src_dir: BorrowedFd<'_>, name: &str, dst_dir: BorrowedFd<'_>) -> io::Result<()> {
    #[cfg(target_os = "macos")]
    {
        const CLONE_NOFOLLOW: u32 = 0x0001;
        const CLONE_NOOWNERCOPY: u32 = 0x0002;
        let name = CString::new(name).map_err(|_| io::Error::from_raw_os_error(libc::EINVAL))?;
        // SAFETY: both descriptors are open for the call's duration (borrowed); `name` is a
        // NUL-terminated string that outlives it.
        if unsafe { libc::clonefileat(src_dir.as_raw_fd(), name.as_ptr(), dst_dir.as_raw_fd(), name.as_ptr(), CLONE_NOFOLLOW | CLONE_NOOWNERCOPY) } != 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (src_dir, name, dst_dir);
        Err(io::Error::from_raw_os_error(libc::ENOTSUP))
    }
}

/// When `pid` started, from `proc_pidinfo(PROC_PIDTBSDINFO)`.
pub fn process_start(pid: i32) -> Option<std::time::SystemTime> {
    let mut info: libc::proc_bsdinfo = unsafe { std::mem::zeroed() };
    let size = std::mem::size_of::<libc::proc_bsdinfo>() as libc::c_int;
    // SAFETY: `info` is a live, writable proc_bsdinfo of exactly `size` bytes.
    let got = unsafe { libc::proc_pidinfo(pid, libc::PROC_PIDTBSDINFO, 0, (&mut info as *mut libc::proc_bsdinfo).cast(), size) };
    (got == size).then(|| std::time::UNIX_EPOCH + std::time::Duration::from_secs(info.pbi_start_tvsec) + std::time::Duration::from_micros(info.pbi_start_tvusec))
}
