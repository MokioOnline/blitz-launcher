//! What the running game is connected to.
//!
//! While the game runs, its network connections are read from the operating system about once a
//! second, and every connection that opens or closes is written to the game's console:
//! where it goes (address and port), where it comes from, and its state. Linux reads /proc,
//! Windows asks `netstat`, macOS asks `lsof`.

use std::collections::BTreeSet;
use std::net::{Ipv4Addr, Ipv6Addr};
use std::sync::Arc;
use std::time::Duration;

use crate::app::Run;

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Conn {
    pub proto: String,
    pub local: String,
    pub remote: String,
    pub state: String,
}

impl Conn {
    fn key(&self) -> String {
        format!("{} {} -> {}", self.proto, self.local, self.remote)
    }

    fn describe(&self) -> String {
        let port = self.remote.rsplit(':').next().and_then(|p| p.parse::<u16>().ok()).unwrap_or(0);
        let what = match port {
            25565 => "  (Minecraft server)",
            443 => "  (https)",
            80 => "  (http)",
            53 => "  (name lookup)",
            _ => "",
        };
        if self.remote.is_empty() {
            format!("{} listening on {}", self.proto, self.local)
        } else {
            format!("{} {} -> {}  {}{}", self.proto, self.local, self.remote, self.state, what)
        }
    }
}

/// `0100007F:0050` (as /proc/net prints it) to `127.0.0.1:80`.
pub fn parse_proc_addr(s: &str) -> Option<String> {
    let (ip, port) = s.split_once(':')?;
    let port = u16::from_str_radix(port, 16).ok()?;
    let word = |h: &str| u32::from_str_radix(h, 16).ok().map(|w| w.to_le_bytes());
    match ip.len() {
        8 => Some(format!("{}:{}", Ipv4Addr::from(word(ip)?), port)),
        32 => {
            let mut b = [0u8; 16];
            for i in 0..4 {
                b[i * 4..i * 4 + 4].copy_from_slice(&word(&ip[i * 8..i * 8 + 8])?);
            }
            let v6 = Ipv6Addr::from(b);
            Some(match v6.to_ipv4_mapped() {
                Some(v4) => format!("{}:{}", v4, port),
                None => format!("[{}]:{}", v6, port),
            })
        }
        _ => None,
    }
}

fn tcp_state(hex: &str) -> &'static str {
    match hex {
        "01" => "ESTABLISHED",
        "02" => "SYN_SENT",
        "03" => "SYN_RECV",
        "04" => "FIN_WAIT1",
        "05" => "FIN_WAIT2",
        "06" => "TIME_WAIT",
        "07" => "CLOSE",
        "08" => "CLOSE_WAIT",
        "09" => "LAST_ACK",
        "0A" => "LISTEN",
        "0B" => "CLOSING",
        _ => "?",
    }
}

fn unspecified(addr: &str) -> bool {
    addr.starts_with("0.0.0.0:0") || addr.starts_with("[::]:0") || addr.ends_with(":0")
}

/// The rows of /proc/net/tcp, tcp6, udp or udp6 that belong to these socket numbers.
pub fn parse_proc_net(text: &str, proto: &str, inodes: &BTreeSet<u64>) -> Vec<Conn> {
    let mut out = Vec::new();
    for line in text.lines().skip(1) {
        let f: Vec<&str> = line.split_whitespace().collect();
        if f.len() < 10 {
            continue;
        }
        let Ok(inode) = f[9].parse::<u64>() else { continue };
        if !inodes.contains(&inode) {
            continue;
        }
        let (Some(local), Some(remote)) = (parse_proc_addr(f[1]), parse_proc_addr(f[2])) else { continue };
        let state = if proto.starts_with("tcp") { tcp_state(&f[3].to_ascii_uppercase()).to_string() } else { "UDP".to_string() };
        if unspecified(&remote) {
            // not connected to anything: a listening socket (or an unconnected UDP socket, which is not interesting)
            if proto.starts_with("tcp") && state == "LISTEN" {
                out.push(Conn { proto: proto.into(), local, remote: String::new(), state });
            }
            continue;
        }
        out.push(Conn { proto: proto.into(), local, remote, state });
    }
    out
}

/// Windows `netstat -ano` output, for one process.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn parse_netstat(text: &str, pid: u32) -> Vec<Conn> {
    let mut out = Vec::new();
    for line in text.lines() {
        let f: Vec<&str> = line.split_whitespace().collect();
        let proto = match f.first() {
            Some(p) if p.eq_ignore_ascii_case("TCP") => "tcp",
            Some(p) if p.eq_ignore_ascii_case("UDP") => "udp",
            _ => continue,
        };
        // TCP: proto local remote state pid; UDP: proto local remote pid
        let (state, p) = if proto == "tcp" { (f.get(3).copied().unwrap_or(""), f.get(4)) } else { ("UDP", f.get(3)) };
        if p.and_then(|p| p.parse::<u32>().ok()) != Some(pid) {
            continue;
        }
        let (local, remote) = (f[1].to_string(), f[2].to_string());
        if remote.starts_with("*") || unspecified(&remote) {
            if state.eq_ignore_ascii_case("LISTENING") {
                out.push(Conn { proto: proto.into(), local, remote: String::new(), state: "LISTEN".into() });
            }
            continue;
        }
        out.push(Conn { proto: proto.into(), local, remote, state: state.to_string() });
    }
    out
}

/// macOS `lsof -nP -a -p PID -i` output.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub fn parse_lsof(text: &str) -> Vec<Conn> {
    let mut out = Vec::new();
    for line in text.lines().skip(1) {
        let proto = if line.contains(" TCP ") { "tcp" } else if line.contains(" UDP ") { "udp" } else { continue };
        let Some(name) = line.split_whitespace().skip(8).next() else { continue };
        let state = line.rsplit_once('(').map(|(_, s)| s.trim_end_matches(')').to_string()).unwrap_or_else(|| "UDP".into());
        match name.split_once("->") {
            Some((l, r)) => out.push(Conn { proto: proto.into(), local: l.into(), remote: r.into(), state }),
            None if state == "LISTEN" => out.push(Conn { proto: proto.into(), local: name.into(), remote: String::new(), state }),
            None => {}
        }
    }
    out
}

#[cfg(target_os = "linux")]
pub fn snapshot(pid: u32) -> Vec<Conn> {
    let mut inodes = BTreeSet::new();
    if let Ok(rd) = std::fs::read_dir(format!("/proc/{}/fd", pid)) {
        for e in rd.flatten() {
            if let Ok(t) = std::fs::read_link(e.path()) {
                let t = t.to_string_lossy().to_string();
                if let Some(n) = t.strip_prefix("socket:[").and_then(|x| x.strip_suffix(']')).and_then(|x| x.parse::<u64>().ok()) {
                    inodes.insert(n);
                }
            }
        }
    }
    let mut out = Vec::new();
    for proto in ["tcp", "tcp6", "udp", "udp6"] {
        if let Ok(text) = std::fs::read_to_string(format!("/proc/{}/net/{}", pid, proto)) {
            out.extend(parse_proc_net(&text, proto, &inodes));
        }
    }
    out
}

#[cfg(target_os = "macos")]
pub fn snapshot(pid: u32) -> Vec<Conn> {
    match std::process::Command::new("lsof").args(["-nP", "-a", "-p", &pid.to_string(), "-i"]).output() {
        Ok(o) => parse_lsof(&String::from_utf8_lossy(&o.stdout)),
        Err(_) => Vec::new(),
    }
}

#[cfg(windows)]
pub fn snapshot(pid: u32) -> Vec<Conn> {
    let mut c = std::process::Command::new("netstat");
    c.arg("-ano");
    crate::launch::hide_window(&mut c);
    match c.output() {
        Ok(o) => parse_netstat(&String::from_utf8_lossy(&o.stdout), pid),
        Err(_) => Vec::new(),
    }
}

#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
pub fn snapshot(_pid: u32) -> Vec<Conn> {
    Vec::new()
}

/// What opened and what closed between two looks.
pub fn changes(before: &BTreeSet<Conn>, now: &BTreeSet<Conn>) -> (Vec<Conn>, Vec<Conn>) {
    let key = |s: &BTreeSet<Conn>| s.iter().map(|c| c.key()).collect::<BTreeSet<_>>();
    let (kb, kn) = (key(before), key(now));
    (now.iter().filter(|c| !kb.contains(&c.key())).cloned().collect(), before.iter().filter(|c| !kn.contains(&c.key())).cloned().collect())
}

/// Watch the game's connections until it stops, writing each change into its console.
pub fn watch(pid: u32, run: Arc<Run>) {
    std::thread::spawn(move || {
        let mut known: BTreeSet<Conn> = BTreeSet::new();
        loop {
            if run.inner.lock().unwrap().state != "running" {
                break;
            }
            let now: BTreeSet<Conn> = snapshot(pid).into_iter().collect();
            let (opened, closed) = changes(&known, &now);
            for c in opened {
                run.log_line(&format!("{} [net game] opened  {}", crate::netlog::stamp(), c.describe()));
            }
            for c in closed {
                run.log_line(&format!("{} [net game] closed  {}", crate::netlog::stamp(), c.describe()));
            }
            known = now;
            std::thread::sleep(Duration::from_millis(1000));
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn proc_net_addresses_are_read_like_the_kernel_writes_them() {
        assert_eq!(parse_proc_addr("0100007F:0050").as_deref(), Some("127.0.0.1:80"));
        assert_eq!(parse_proc_addr("0F02A8C0:C350").as_deref(), Some("192.168.2.15:50000"));
        // 2001:db8::1 as four little-endian words
        assert_eq!(parse_proc_addr("B80D0120000000000000000001000000:01BB").as_deref(), Some("[2001:db8::1]:443"));
        // an IPv4 address inside an IPv6 socket
        assert_eq!(parse_proc_addr("0000000000000000FFFF00000100007F:63DD").as_deref(), Some("127.0.0.1:25565"));
        assert!(parse_proc_addr("nonsense").is_none());
    }

    #[test]
    fn only_the_games_own_sockets_are_listed() {
        let tcp = "  sl  local_address rem_address   st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode\n\
   0: 0F02A8C0:C350 0100007F:63DD 01 00000000:00000000 00:00000000 00000000  1000        0 5555 1 0000 100 0 0 10 0\n\
   1: 0F02A8C0:C351 0100007F:0050 01 00000000:00000000 00:00000000 00000000  1000        0 7777 1 0000 100 0 0 10 0\n\
   2: 00000000:1F90 00000000:0000 0A 00000000:00000000 00:00000000 00000000  1000        0 5556 1 0000 100 0 0 10 0\n";
        let inodes: BTreeSet<u64> = [5555, 5556].into_iter().collect();
        let c = parse_proc_net(tcp, "tcp", &inodes);
        assert_eq!(c.len(), 2, "{:?}", c);
        assert_eq!((c[0].remote.as_str(), c[0].state.as_str()), ("127.0.0.1:25565", "ESTABLISHED"));
        assert_eq!((c[1].state.as_str(), c[1].remote.as_str()), ("LISTEN", ""));
        assert!(c[0].describe().contains("Minecraft server"));
        assert!(c[1].describe().contains("listening on"));
    }

    #[test]
    fn windows_and_mac_output_is_read_too() {
        let ns = "Active Connections\n\n  Proto  Local Address          Foreign Address        State           PID\n  TCP    192.168.1.5:50123      203.0.113.9:25565      ESTABLISHED     4242\n  TCP    192.168.1.5:50124      198.51.100.2:443       ESTABLISHED     999\n  TCP    0.0.0.0:8080           0.0.0.0:0              LISTENING       4242\n  UDP    0.0.0.0:5353           *:*                                    4242\n";
        let c = parse_netstat(ns, 4242);
        assert_eq!(c.len(), 2, "{:?}", c);
        assert_eq!(c[0].remote, "203.0.113.9:25565");
        let ls = "COMMAND PID USER FD TYPE DEVICE SIZE/OFF NODE NAME\njava 4242 me 56u IPv4 0xabc 0t0 TCP 192.168.1.5:50123->203.0.113.9:25565 (ESTABLISHED)\njava 4242 me 57u IPv4 0xabd 0t0 TCP *:8080 (LISTEN)\n";
        let m = parse_lsof(ls);
        assert_eq!(m.len(), 2, "{:?}", m);
        assert_eq!((m[0].remote.as_str(), m[0].state.as_str()), ("203.0.113.9:25565", "ESTABLISHED"));
    }

    #[test]
    fn opened_and_closed_connections_are_told_apart() {
        let c = |r: &str| Conn { proto: "tcp".into(), local: "10.0.0.2:50000".into(), remote: r.into(), state: "ESTABLISHED".into() };
        let before: BTreeSet<Conn> = [c("1.1.1.1:443"), c("2.2.2.2:25565")].into_iter().collect();
        let now: BTreeSet<Conn> = [c("2.2.2.2:25565"), c("3.3.3.3:443")].into_iter().collect();
        let (opened, closed) = changes(&before, &now);
        assert_eq!((opened.len(), opened[0].remote.as_str()), (1, "3.3.3.3:443"));
        assert_eq!((closed.len(), closed[0].remote.as_str()), (1, "1.1.1.1:443"));
    }

    #[test]
    #[cfg(target_os = "linux")]
    fn the_real_snapshot_sees_a_real_connection_of_this_process() {
        // open a real local TCP connection and find it in this very process
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let _client = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
        let (_server_side, _) = listener.accept().unwrap();
        let conns = snapshot(std::process::id());
        let want = format!("127.0.0.1:{}", port);
        assert!(conns.iter().any(|c| c.remote == want && c.state == "ESTABLISHED"), "connection to {} not found in {:?}", want, conns);
        assert!(conns.iter().any(|c| c.remote.is_empty() && c.local == want && c.state == "LISTEN"), "the listening socket was not found");
    }
}
