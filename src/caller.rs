//! Whether a request to the daemon comes from a process one of its ships started, and which ship. The page has no
//! login: this is what keeps the Admiral's own commands from a ship's shell, and a ship's facts in her own name. It
//! reads who holds the other end of the connection, so it is a net, not authentication: a process detached from its
//! ship and stripped of her mark passes (see the README).

use std::collections::HashMap;
use std::net::{IpAddr, SocketAddr, UdpSocket};
use std::os::unix::fs::MetadataExt;

/// (ship, operation)
type Seat = (i64, i64);

#[derive(Debug, PartialEq)]
pub enum Caller {
    /// No ship's process: the daemon's window, a browser, another machine.
    Outside,
    /// A ship's process, or one that counts as one; her seat, when it can be told.
    Ship(Option<Seat>),
}

fn our_port() -> String {
    crate::shells::mark(0, 0).split('/').next().unwrap_or("").to_string() + "/"
}

/// Marks everything the daemon starts, to be called before any thread: git runs hooks on the ships' work, and what a
/// hook leaves behind must still be told apart. Replaces a mark inherited from a ship's shell that restarted the daemon.
pub fn mark_daemon() {
    std::env::set_var(crate::shells::MARK, format!("{}daemon", our_port()));
}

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

/// The network process of the system's WebKit, which holds the connections of a window: told by the program it runs,
/// which only root can have written, not by its name.
fn is_web_process(pid: u32) -> bool {
    let exe = format!("/proc/{pid}/exe");
    let named = std::fs::read_link(&exe).is_ok_and(|p| {
        p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.trim_end_matches(" (deleted)") == "WebKitNetworkProcess")
    });
    named && std::fs::metadata(&exe).is_ok_and(|m| m.uid() == 0)
}

/// Whose `pid` is (`ships`: the processes of those running now). Below a running ship's process it is hers, whatever its
/// mark says. Below the daemon, only its own window is the Admiral's: what else it starts (git and its hooks, officers)
/// works on the ships' behalf. Elsewhere the mark of this daemon tells, for what outlived its ship or the daemon's child.
fn crew(pid: u32, ships: &HashMap<u32, Seat>) -> Caller {
    let daemon = std::process::id();
    let port = our_port();
    // The nearest mark of this daemon above `pid`, with the seat it names if it names one.
    let mut marked: Option<Option<Seat>> = None;
    let mut at = Some(pid);
    while let Some(p) = at.filter(|p| *p > 1) {
        if let Some(seat) = ships.get(&p) { return Caller::Ship(Some(*seat)); }
        // The daemon holding a connection itself: no request of a ship's.
        if p == daemon { return Caller::Outside; }
        let up = parent(p);
        if up == Some(daemon) && is_web_process(p) { return Caller::Outside; }
        if marked.is_none() {
            marked = mark_of(p).and_then(|m| m.strip_prefix(&port).map(|rest| {
                let (ship, op) = rest.split_once('/')?;
                Some((ship.parse().ok()?, op.parse().ok()?))
            }));
        }
        if up == Some(daemon) { return Caller::Ship(marked.flatten()); }
        at = up;
    }
    marked.map_or(Caller::Outside, Caller::Ship)
}

/// Reads of the kernel's table before a client counts as gone.
const READS: usize = 3;

/// Whose the client at `peer`, talking to our port, is. A client of this machine that cannot be told (gone already, or
/// hidden from us) counts as a ship's; another machine, another user's process and a system without /proc do not.
pub fn who(peer: SocketAddr, port: u16, ships: &HashMap<u32, Seat>) -> Caller {
    const TABLES: [&str; 2] = ["/proc/net/tcp", "/proc/net/tcp6"];
    if TABLES.iter().all(|t| std::fs::File::open(t).is_err()) { return Caller::Outside; }
    let peer = SocketAddr::new(peer.ip().to_canonical(), peer.port());
    let find = || TABLES.iter().filter_map(|t| std::fs::read_to_string(t).ok()).flat_map(|t| t.lines().skip(1).filter_map(end).collect::<Vec<_>>()).find(|e| e.at == peer && e.to == port);
    // The kernel gives the table in pieces: with connections coming and going, one read may miss a line.
    let Some(client) = (0..READS).find_map(|_| find()) else {
        // An address one can listen on is this machine's.
        return if UdpSocket::bind((peer.ip(), 0)).is_ok() { Caller::Ship(None) } else { Caller::Outside };
    };
    if client.inode == 0 { return Caller::Ship(None); }
    if std::fs::metadata("/proc/self").ok().map(|m| m.uid()) != Some(client.uid) { return Caller::Outside; }
    let holders = holders(client.inode);
    if holders.is_empty() { return Caller::Ship(None); }
    // Held by several: a ship's if any of them is, with the seat of one that has it.
    let ships: Vec<Caller> = holders.iter().map(|p| crew(*p, ships)).filter(|c| *c != Caller::Outside).collect();
    let seat = ships.iter().find_map(|c| match c { Caller::Ship(s) => *s, Caller::Outside => None });
    if ships.is_empty() { Caller::Outside } else { Caller::Ship(seat) }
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
        let me = HashMap::from([(std::process::id(), (3, 7))]);
        assert_eq!(who(peer, port, &HashMap::new()), Caller::Outside);
        assert_eq!(who(peer, port, &me), Caller::Ship(Some((3, 7))));
        // Gone before it could be asked who it was: refused.
        drop(client);
        std::thread::sleep(std::time::Duration::from_millis(50));
        assert_eq!(who(peer, port, &HashMap::new()), Caller::Ship(None));
        // Another machine is the Admiral's phone.
        assert_eq!(who("203.0.113.7:50000".parse().unwrap(), port, &HashMap::new()), Caller::Outside);
    }

    /// A child of the daemon that is not its window, as a git hook is, with no mark at all.
    #[test]
    fn what_the_daemon_starts_is_not_the_admiral() {
        let server = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = server.local_addr().unwrap().port();
        let mut child = std::process::Command::new("bash").arg("-c").arg(format!("exec 3<>/dev/tcp/127.0.0.1/{port}; read -t 20 <&3"))
            .env_remove(crate::shells::MARK).spawn().unwrap();
        let (_held, peer) = server.accept().unwrap();
        assert_eq!(who(peer, port, &HashMap::new()), Caller::Ship(None));
        assert!(!is_web_process(child.id()));
        let _ = child.kill();
        let _ = child.wait();
    }
}
