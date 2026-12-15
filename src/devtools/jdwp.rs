//! A tiny client for the Java Debug Wire Protocol, with just what hot-swapping needs.
//!
//! The game of a developer project is started with a debug agent that listens on 127.0.0.1 only.
//! After a build, this connects to it and asks the JVM to replace the code of classes that are
//! already running (`VirtualMachine.RedefineClasses`). The JVM allows that only for changes inside
//! method bodies; anything bigger is refused with one of the error codes in `RESTART_CODES`.

use std::fmt;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::time::Duration;

/// The JVM's refusal codes meaning "this change cannot be applied to a running game".
pub const RESTART_CODES: std::ops::RangeInclusive<u16> = 60..=71;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum JdwpError {
    Io(String),
    /// The JVM answered with an error code.
    Vm(u16),
    Protocol(String),
}

impl fmt::Display for JdwpError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            JdwpError::Io(e) => write!(f, "could not talk to the game ({})", e),
            JdwpError::Vm(c) => write!(f, "the game refused the change ({})", describe(*c)),
            JdwpError::Protocol(e) => write!(f, "unexpected answer from the game ({})", e),
        }
    }
}

impl From<std::io::Error> for JdwpError {
    fn from(e: std::io::Error) -> Self {
        JdwpError::Io(e.to_string())
    }
}

/// A short human reason for a JVM error code.
pub fn describe(code: u16) -> &'static str {
    match code {
        60 => "the class file is not valid",
        62 => "the new code failed verification",
        63 => "a method was added",
        64 => "fields were added, removed or changed",
        66 => "the class hierarchy changed",
        67 => "a method was removed",
        68 => "the class file version is not supported",
        69 => "the class name changed",
        70 => "the class's modifiers changed",
        71 => "a method's modifiers or signature changed",
        61 | 65 => "the class could not be redefined",
        _ => "unsupported change",
    }
}

pub struct Conn {
    s: TcpStream,
    next: u32,
    ref_size: usize,
}

fn be(n: &[u8]) -> u64 {
    n.iter().fold(0u64, |a, b| (a << 8) | *b as u64)
}

impl Conn {
    /// Connect to the game's debug port and shake hands.
    pub fn connect(port: u16, timeout: Duration) -> Result<Conn, JdwpError> {
        let addr: SocketAddr = ([127, 0, 0, 1], port).into();
        let mut s = TcpStream::connect_timeout(&addr, timeout)?;
        s.set_read_timeout(Some(timeout))?;
        s.set_write_timeout(Some(timeout))?;
        let _ = s.set_nodelay(true);
        s.write_all(b"JDWP-Handshake")?;
        let mut hs = [0u8; 14];
        s.read_exact(&mut hs)?;
        if &hs != b"JDWP-Handshake" {
            return Err(JdwpError::Protocol("handshake".into()));
        }
        let mut c = Conn { s, next: 1, ref_size: 8 };
        // VirtualMachine.IDSizes: fieldID, methodID, objectID, referenceTypeID, frameID
        let r = c.cmd(1, 7, &[])?;
        if r.len() < 20 {
            return Err(JdwpError::Protocol("id sizes".into()));
        }
        c.ref_size = be(&r[12..16]) as usize;
        if !(1..=8).contains(&c.ref_size) {
            return Err(JdwpError::Protocol("reference id size".into()));
        }
        Ok(c)
    }

    fn cmd(&mut self, set: u8, cmd: u8, data: &[u8]) -> Result<Vec<u8>, JdwpError> {
        let id = self.next;
        self.next += 1;
        let mut p = Vec::with_capacity(11 + data.len());
        p.extend_from_slice(&((11 + data.len()) as u32).to_be_bytes());
        p.extend_from_slice(&id.to_be_bytes());
        p.push(0);
        p.push(set);
        p.push(cmd);
        p.extend_from_slice(data);
        self.s.write_all(&p)?;
        loop {
            let mut h = [0u8; 11];
            self.s.read_exact(&mut h)?;
            let len = u32::from_be_bytes([h[0], h[1], h[2], h[3]]) as usize;
            let rid = u32::from_be_bytes([h[4], h[5], h[6], h[7]]);
            let flags = h[8];
            if len < 11 || len > 64 * 1024 * 1024 {
                return Err(JdwpError::Protocol("packet length".into()));
            }
            let mut body = vec![0u8; len - 11];
            self.s.read_exact(&mut body)?;
            // packets the JVM starts itself (events) are not answers; skip them
            if flags & 0x80 == 0 || rid != id {
                continue;
            }
            let code = u16::from_be_bytes([h[9], h[10]]);
            return if code == 0 { Ok(body) } else { Err(JdwpError::Vm(code)) };
        }
    }

    /// Whether this JVM can replace the code of loaded classes at all.
    pub fn can_redefine(&mut self) -> Result<bool, JdwpError> {
        // VirtualMachine.CapabilitiesNew: the 8th flag is canRedefineClasses
        let r = self.cmd(1, 17, &[])?;
        Ok(r.get(7).copied().unwrap_or(0) != 0)
    }

    /// Ids of every loaded class with this JNI signature (for example `Lcom/example/Foo;`).
    pub fn loaded_classes(&mut self, signature: &str) -> Result<Vec<u64>, JdwpError> {
        let mut d = Vec::new();
        d.extend_from_slice(&(signature.len() as u32).to_be_bytes());
        d.extend_from_slice(signature.as_bytes());
        let r = self.cmd(1, 2, &d)?;
        if r.len() < 4 {
            return Err(JdwpError::Protocol("class list".into()));
        }
        let n = be(&r[0..4]) as usize;
        let mut out = Vec::new();
        let mut at = 4;
        for _ in 0..n {
            // refTypeTag (1) + referenceTypeID + status (4)
            if at + 1 + self.ref_size + 4 > r.len() {
                return Err(JdwpError::Protocol("class list".into()));
            }
            out.push(be(&r[at + 1..at + 1 + self.ref_size]));
            at += 1 + self.ref_size + 4;
        }
        Ok(out)
    }

    /// Replace the code of these classes. All succeed or none do.
    pub fn redefine(&mut self, defs: &[(u64, &[u8])]) -> Result<(), JdwpError> {
        let mut d = Vec::new();
        d.extend_from_slice(&(defs.len() as u32).to_be_bytes());
        for (id, bytes) in defs {
            d.extend_from_slice(&id.to_be_bytes()[8 - self.ref_size..]);
            d.extend_from_slice(&(bytes.len() as u32).to_be_bytes());
            d.extend_from_slice(bytes);
        }
        self.cmd(1, 18, &d).map(|_| ())
    }
}

/// `com/example/Foo.class` -> `Lcom/example/Foo;`
pub fn signature_of(entry: &str) -> String {
    format!("L{};", entry.trim_end_matches(".class"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signatures_follow_the_jni_form() {
        assert_eq!(signature_of("com/example/Foo.class"), "Lcom/example/Foo;");
        assert_eq!(signature_of("Main$1.class"), "LMain$1;");
    }

    #[test]
    fn restart_codes_cover_structural_refusals_only() {
        for c in [63, 64, 66, 67, 70, 71] {
            assert!(RESTART_CODES.contains(&c), "{c}");
        }
        for c in [10, 21, 112, 99] {
            assert!(!RESTART_CODES.contains(&c), "{c}");
        }
        assert_eq!(describe(63), "a method was added");
    }

    #[test]
    fn connecting_to_nothing_is_an_error_not_a_hang() {
        let t = std::time::Instant::now();
        assert!(Conn::connect(1, Duration::from_millis(500)).is_err());
        assert!(t.elapsed() < Duration::from_secs(5));
    }
}
