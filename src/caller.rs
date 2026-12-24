//! Whether a request to the daemon comes from a process one of its ships started. The page has no login: this is what
//! keeps the Admiral's own commands from a ship's shell. It reads who holds the other end of the connection, so it is
//! a net, not authentication: a process detached from its ship and stripped of her mark passes (see the README).

use std::collections::HashSet;
use std::net::{IpAddr, SocketAddr, UdpSocket};

/// One end of a TCP connection of this machine: its address, the port it talks to, its owner and its socket (0 once closed).
struct End { at: SocketAddr, to: u16, uid: u32, inode: u64 }

/// "0100007F:1CAD" (and 32 digits for IPv6): words of the address in the machine's own order.
fn address(t: &str) -> Option<SocketAddr> {
    let (ip, port) = t.split_once(':')?;
    let bytes: Vec<u8> = ip.as_bytes().chunks(8)
        .map(|w| Some(u32::from_str_radix(std::str::from_utf8(w).ok()?, 16).ok()?.to_ne_bytes()))
        .collect::<Option<Vec<_>>>()?.concat();
    let ip = <[u8; 4]>::try_from(&bytes[..]).map(IpAddr::from).or_else(|_| <[u8; 16]>::try_from(&bytes[..]).map(IpAddr::from)).ok()?;
    Some(SocketAddr::new(ip.to_canonical(), u16::from_str_radix(port, 16).ok()?))
}

fn end(line: &str) -> Option<End> {
    let f: Vec<&str> = line.split_whitespace().collect();
    Some(End { at: address(f.get(1)?)?, to: address(f.get(2)?)?.port(), uid: f.get(7)?.parse().ok()?, inode: f.get(9)?.parse().ok()? })
}

/// The processes that hold this socket, among those this user may look into.
fn holders(inode: u64) -> Vec<u32> {
    let socket = format!("socket:[{inode}]");
    std::fs::read_dir("/proc").into_iter().flatten().flatten().filter_map(|e| {
        let pid: u32 = e.file_name().to_str()?.parse().ok()?;
        std::fs::read_dir(e.path().join("fd")).ok()?.flatten()
            .any(|fd| std::fs::read_link(fd.path()).is_ok_and(|l| l.as_os_str() == socket.as_str())).then_some(pid)
    }).collect()
}

fn parent(pid: u32) -> Option<u32> {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    // After the name, which may hold spaces: state, parent, …
    stat.rsplit_once(") ")?.1.split(' ').nth(1)?.parse().ok()
}

fn mark_of(pid: u32) -> Option<String> {
    let env = std::fs::read(format!("/proc/{pid}/environ")).ok()?;
    let key = format!("{}=", crate::shells::MARK);
    env.split(|b| *b == 0).find_map(|v| std::str::from_utf8(v).ok()?.strip_prefix(&key).map(String::from))
}

/// `pid` or one of those above it is a ship's process, or carries the mark of this daemon's ships. Up to the daemon itself,
/// whose own window is the Admiral's: a mark the daemon inherited, when a ship's shell restarted it, says nothing.
fn of_a_ship(pid: u32, ships: &HashSet<u32>) -> bool {
    let all = crate::shells::mark(0, 0);
    let port = all.split_inclusive('/').next().unwrap_or("");
    let inherited = std::env::var(crate::shells::MARK).ok();
    let mut at = Some(pid);
    while let Some(p) = at.filter(|p| *p > 1) {
        if ships.contains(&p) { return true; }
        if p == std::process::id() { return false; }
        if mark_of(p).is_some_and(|m| m.starts_with(port) && Some(&m) != inherited.as_ref()) { return true; }
        at = parent(p);
    }
    false
}

/// Whether the client at `peer`, talking to our port, is one of the ships' processes (`ships`: those running now). A
/// client of this machine that cannot be told (gone already, or hidden from us) counts as one; another machine, another
/// user's process and a system without /proc do not.
pub fn is_a_ship(peer: SocketAddr, port: u16, ships: &HashSet<u32>) -> bool {
    let tables: Vec<String> = ["/proc/net/tcp", "/proc/net/tcp6"].iter().filter_map(|t| std::fs::read_to_string(t).ok()).collect();
    if tables.is_empty() { return false; }
    let peer = SocketAddr::new(peer.ip().to_canonical(), peer.port());
    let Some(client) = tables.iter().flat_map(|t| t.lines().skip(1).filter_map(end)).find(|e| e.at == peer && e.to == port) else {
        // An address one can listen on is this machine's.
        return UdpSocket::bind((peer.ip(), 0)).is_ok();
    };
    if client.inode == 0 { return true; }
    let us = std::fs::metadata("/proc/self").map(|m| std::os::unix::fs::MetadataExt::uid(&m)).ok();
    if Some(client.uid) != us { return false; }
    let holders = holders(client.inode);
    holders.is_empty() || holders.iter().any(|p| of_a_ship(*p, ships))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::{TcpListener, TcpStream};

    #[test]
    #[cfg(target_endian = "little")]
    fn addresses_of_the_kernels_table_are_read() {
        assert_eq!(address("0100007F:1CAD"), Some("127.0.0.1:7341".parse().unwrap()));
        assert_eq!(address("0000000000000000FFFF00000100007F:0050"), Some("127.0.0.1:80".parse().unwrap()));
        assert_eq!(address("00000000000000000000000001000000:0050"), Some("[::1]:80".parse().unwrap()));
    }

    /// The test process stands for the daemon itself and then for a ship: it holds the client's end of the connection.
    #[test]
    fn a_client_is_told_by_the_process_that_holds_its_end() {
        let server = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = server.local_addr().unwrap().port();
        let client = TcpStream::connect(("127.0.0.1", port)).unwrap();
        let (_held, peer) = server.accept().unwrap();
        assert!(!is_a_ship(peer, port, &HashSet::new()));
        assert!(is_a_ship(peer, port, &HashSet::from([std::process::id()])));
        // Gone before it could be asked who it was: refused.
        drop(client);
        std::thread::sleep(std::time::Duration::from_millis(50));
        assert!(is_a_ship(peer, port, &HashSet::new()));
        // Another machine is the Admiral's phone.
        assert!(!is_a_ship("203.0.113.7:50000".parse().unwrap(), port, &HashSet::new()));
    }
}
