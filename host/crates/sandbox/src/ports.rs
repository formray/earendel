//! The run-scoped test-port lease: `_TestPorts` and `_local_addresses`.
//!
//! Every socket here is a `socket2::Socket` with its options set explicitly. A `std` or `tokio`
//! listener sets `SO_REUSEADDR` (measured, LEARNINGS 2026-10-25): used for the wildcard guards it
//! would let a sandboxed program bind the leased port on the LAN address.

use std::collections::BTreeSet;
use std::io;
use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr, SocketAddrV4, SocketAddrV6};

use socket2::{Domain, Socket, Type};

use crate::{ffi, WorkspaceError, TEST_PORT_COUNT};

/// One bindable local address without port: `(family, address-tuple-without-port)` in Python.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LocalAddress {
    V4(Ipv4Addr),
    /// Address and scope id (flowinfo is always 0).
    V6(Ipv6Addr, u32),
}

impl LocalAddress {
    /// Python's sort key: `(family, (inet_ntop(...), [0, scope]))` with AF_INET=2 < AF_INET6=30.
    fn sort_key(&self) -> (u8, String, u32) {
        match self {
            LocalAddress::V4(address) => (libc::AF_INET as u8, address.to_string(), 0),
            LocalAddress::V6(address, scope) => (libc::AF_INET6 as u8, address.to_string(), *scope),
        }
    }

    /// The same address on `port`.
    pub fn with_port(&self, port: u16) -> SocketAddr {
        match self {
            LocalAddress::V4(address) => SocketAddr::V4(SocketAddrV4::new(*address, port)),
            LocalAddress::V6(address, scope) => {
                SocketAddr::V6(SocketAddrV6::new(*address, port, 0, *scope))
            }
        }
    }
}

impl PartialOrd for LocalAddress {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for LocalAddress {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.sort_key().cmp(&other.sort_key())
    }
}

/// `_local_addresses()`: every local IPv4/IPv6 address as a bindable address without port.
///
/// getifaddrs(3) through libSystem; macOS embeds a link-local scope in bytes 2-3 (KAME).
/// Fails when the list cannot be read: callers then lease no ports at all.
pub fn local_addresses() -> io::Result<BTreeSet<LocalAddress>> {
    let mut found = BTreeSet::new();
    for entry in ffi::getifaddrs()? {
        let raw = &entry.sockaddr;
        if i32::from(entry.family) == libc::AF_INET && raw.len() >= 8 {
            found.insert(LocalAddress::V4(Ipv4Addr::new(
                raw[4], raw[5], raw[6], raw[7],
            )));
        } else if i32::from(entry.family) == libc::AF_INET6 && raw.len() >= 28 {
            let mut address: [u8; 16] = raw[8..24].try_into().expect("16 bytes");
            // `int.from_bytes(raw[24:28], sys.byteorder)`
            let mut scope = u32::from_ne_bytes(raw[24..28].try_into().expect("4 bytes"));
            if address[0] == 0xfe && address[1] & 0xc0 == 0x80 {
                if scope == 0 {
                    scope = u32::from(u16::from_be_bytes([address[2], address[3]]));
                }
                address[2] = 0;
                address[3] = 0;
            }
            found.insert(LocalAddress::V6(Ipv6Addr::from(address), scope));
        }
    }
    Ok(found)
}

/// Which part of the lease a socket is (for audits and tests).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    /// 127.0.0.1:P, freed by [`TestPorts::hand_over`].
    Holder,
    /// A wildcard or another local address on P, kept until [`TestPorts::close`].
    Guard,
}

/// What the kernel reports for one socket of the lease.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SocketState {
    pub role: Role,
    pub local: SocketAddr,
    pub reuse_address: bool,
    pub only_v6: Option<bool>,
}

/// Run-scoped loopback ports for one sandboxed test run or command.
///
/// SBPL cannot name an address: "(local tcp "localhost:P")" admits port P on every local
/// address, the LAN one and the wildcard included (measured 2026-10-20). So the host makes
/// 127.0.0.1:P the only address left for the child, with sockets it keeps bound (never
/// listening, so a stray connection is refused): the wildcards 0.0.0.0:P and [::]:P, every
/// other local address on P (link-local, LAN, VPN, [::1]) and 127.0.0.1:P itself until
/// hand_over, called right before spawn. On BSD sockets an exact address held by another
/// socket cannot be bound again, and a specific address under a held wildcard needs
/// SO_REUSEADDR, which Node, socketserver and asyncio servers set. The policy names exactly
/// these ports; port 0 and any other port stay denied. Passing listening fds instead would not
/// survive runners that start their own processes. Residual risks, both bounded by the run's
/// timeout: another local process binding 127.0.0.1:P between hand_over and the child's bind
/// (then the child's bind fails and its connections reach that process), and an interface
/// address that appears during the run.
#[derive(Debug)]
pub struct TestPorts {
    pub ports: Vec<u16>,
    holders: Vec<Socket>,
    guards: Vec<Socket>,
}

impl TestPorts {
    /// `_TestPorts(count)` over this Mac's addresses.
    pub fn new(count: usize) -> Result<TestPorts, WorkspaceError> {
        let mut addresses = local_addresses().map_err(|_| WorkspaceError::TestPortsUnavailable)?;
        addresses.remove(&LocalAddress::V4(Ipv4Addr::LOCALHOST));
        Self::with_addresses(count, &addresses.into_iter().collect::<Vec<_>>())
    }

    /// `_TestPorts()` with `TEST_PORT_COUNT` ports.
    pub fn lease() -> Result<TestPorts, WorkspaceError> {
        Self::new(TEST_PORT_COUNT)
    }

    /// The constructor body with the address list given (sorted, without 127.0.0.1).
    pub fn with_addresses(
        count: usize,
        addresses: &[LocalAddress],
    ) -> Result<TestPorts, WorkspaceError> {
        let mut addresses = addresses.to_vec();
        addresses.sort();
        let mut lease = TestPorts {
            ports: Vec::new(),
            holders: Vec::new(),
            guards: Vec::new(),
        };
        for _ in 0..8 * count {
            if lease.ports.len() == count {
                break;
            }
            if let Some((port, holder, guards)) = Self::reserve(&addresses) {
                lease.ports.push(port);
                lease.holders.push(holder);
                lease.guards.extend(guards);
            }
        }
        if lease.ports.len() != count {
            lease.close();
            return Err(WorkspaceError::TestPortsUnavailable);
        }
        Ok(lease)
    }

    /// `bound(family, address, reuse)`: a new TCP socket, IPv6-only for IPv6, `SO_REUSEADDR`
    /// exactly as asked (explicitly off for the wildcards), bound, not listening.
    fn bound(address: SocketAddr, reuse: bool) -> io::Result<Socket> {
        let domain = if address.is_ipv6() {
            Domain::IPV6
        } else {
            Domain::IPV4
        };
        let socket = Socket::new(domain, Type::STREAM, None)?;
        if address.is_ipv6() {
            socket.set_only_v6(true)?;
        }
        socket.set_reuse_address(reuse)?;
        socket.bind(&address.into())?;
        Ok(socket)
    }

    /// `_reserve(addresses)`: one port with every address but 127.0.0.1 guarded, or None.
    fn reserve(addresses: &[LocalAddress]) -> Option<(u16, Socket, Vec<Socket>)> {
        let attempt = || -> io::Result<(u16, Socket, Vec<Socket>)> {
            let mut opened = Vec::new();
            let wildcard = Self::bound(SocketAddr::from((Ipv4Addr::UNSPECIFIED, 0)), false)?;
            let port = wildcard
                .local_addr()?
                .as_socket()
                .map(|a| a.port())
                .ok_or(io::ErrorKind::InvalidData)?;
            opened.push(wildcard);
            opened.push(Self::bound(
                SocketAddr::from((Ipv6Addr::UNSPECIFIED, port)),
                false,
            )?);
            for address in addresses {
                match Self::bound(address.with_port(port), true) {
                    Ok(socket) => opened.push(socket),
                    // Not bindable by anyone: nothing to guard.
                    Err(error) if error.raw_os_error() == Some(libc::EADDRNOTAVAIL) => {}
                    Err(error) => return Err(error),
                }
            }
            let holder = Self::bound(SocketAddr::from((Ipv4Addr::LOCALHOST, port)), true)?;
            Ok((port, holder, opened))
        };
        // On error every socket opened so far is closed when dropped.
        attempt().ok()
    }

    /// Immediately before spawn: free 127.0.0.1 on each port for the child; guards stay.
    pub fn hand_over(&mut self) {
        self.holders.clear();
    }

    pub fn close(&mut self) {
        self.holders.clear();
        self.guards.clear();
    }

    /// The kernel's view of every socket still held (address, `SO_REUSEADDR`, `IPV6_V6ONLY`).
    pub fn sockets(&self) -> io::Result<Vec<SocketState>> {
        let rows = self
            .holders
            .iter()
            .map(|s| (Role::Holder, s))
            .chain(self.guards.iter().map(|s| (Role::Guard, s)));
        rows.map(|(role, socket)| {
            let local = socket
                .local_addr()?
                .as_socket()
                .ok_or(io::ErrorKind::InvalidData)?;
            let only_v6 = if local.is_ipv6() {
                Some(socket.only_v6()?)
            } else {
                None
            };
            Ok(SocketState {
                role,
                local,
                reuse_address: socket.reuse_address()?,
                only_v6,
            })
        })
        .collect()
    }
}

/// TCP listeners of the active command's group, including child servers.
/// No request is sent to the server. An address printed to stdout is not evidence.
pub fn service_ports(group: i32) -> Vec<u16> {
    if group <= 1 { return Vec::new() }
    let Ok(out) = earendel_child::command("/usr/sbin/lsof")
        .args(["-nP", "-a", &format!("-g{group}"), "-iTCP", "-sTCP:LISTEN", "-Fpn"])
        .stdin(std::process::Stdio::null()).stderr(std::process::Stdio::null()).output() else {
        return Vec::new();
    };
    if !out.status.success() { return Vec::new() }
    String::from_utf8_lossy(&out.stdout).lines()
        .filter_map(|line| line.strip_prefix('n')?.rsplit_once(':'))
        .filter(|(addr, _)| matches!(*addr, "*" | "[::]" | "0.0.0.0" | "127.0.0.1" | "[::1]"))
        .filter_map(|(_, port)| port.parse::<u16>().ok().filter(|p| *p != 0))
        .collect::<BTreeSet<_>>().into_iter().take(32).collect()
}

/// Whether a process that began at or after `since` listens on TCP `port` on this Mac (lsof): the
/// port a run printed is then its own server, not the engine or another service it only names. No
/// connection is made, so a server that waits for exactly one visitor keeps it.
pub fn own_listener(port: u16, since: std::time::SystemTime) -> bool {
    let Ok(out) = earendel_child::command("/usr/sbin/lsof").args(["-nP", &format!("-iTCP:{port}"), "-sTCP:LISTEN", "-Fp"]).stdin(std::process::Stdio::null()).stderr(std::process::Stdio::null()).output() else {
        return false;
    };
    let since = since - std::time::Duration::from_millis(500);
    String::from_utf8_lossy(&out.stdout).lines()
        .filter_map(|line| line.strip_prefix('p')?.parse::<i32>().ok())
        .any(|pid| ffi::process_start(pid).is_some_and(|began| began >= since))
}
