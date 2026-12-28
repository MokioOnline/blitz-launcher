//! A record of the launcher's own network traffic, shown in the console.
//!
//! Every request the launcher sends and every answer it gets is written here by `http.rs`:
//! where it goes (host, the address the name resolved to, port, https or not), what it asked for,
//! how big the answer was and how long it took. Secrets never show: tokens, keys and passwords in
//! addresses are replaced, and header values are hidden unless they are harmless.

use std::collections::{HashMap, VecDeque};
use std::net::ToSocketAddrs;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

const KEEP: usize = 4000;

struct Log {
    events: VecDeque<(u64, String)>,
    next: u64,
    dns: HashMap<String, (Instant, String)>,
}

fn log() -> &'static Mutex<Log> {
    static L: OnceLock<Mutex<Log>> = OnceLock::new();
    L.get_or_init(|| Mutex::new(Log { events: VecDeque::new(), next: 0, dns: HashMap::new() }))
}

fn started() -> Instant {
    static S: OnceLock<Instant> = OnceLock::new();
    *S.get_or_init(Instant::now)
}

/// Call once at startup so the time stamps count from the launcher's start.
pub fn init() {
    let _ = started();
}

/// `+01:02.345`: how long the launcher has been running.
pub fn stamp() -> String {
    let t = started().elapsed();
    format!("+{:02}:{:02}.{:03}", t.as_secs() / 60, t.as_secs() % 60, t.subsec_millis())
}

/// Add one line (the time stamp is put in front).
pub fn push(line: String) {
    let line = format!("{} {}", stamp(), line);
    let mut l = log().lock().unwrap();
    let n = l.next;
    l.next += 1;
    l.events.push_back((n, line));
    while l.events.len() > KEEP {
        l.events.pop_front();
    }
}

/// The lines added since `from` (an earlier `next`), and the new `next`.
pub fn since(from: u64) -> (Vec<String>, u64) {
    let l = log().lock().unwrap();
    let lines = l.events.iter().filter(|(n, _)| *n >= from).map(|(_, s)| s.clone()).collect();
    (lines, l.next)
}

/// The last `n` lines, and the `next` to continue from.
pub fn tail(n: usize) -> (Vec<String>, u64) {
    let l = log().lock().unwrap();
    let skip = l.events.len().saturating_sub(n);
    (l.events.iter().skip(skip).map(|(_, s)| s.clone()).collect(), l.next)
}

/// Does this line belong to the network traffic (as opposed to the game's own output)?
pub fn is_net_line(line: &str) -> bool {
    line.contains("[net ")
}

/* ------------------------------------------------------------------ */
/* Keeping secrets out                                                 */
/* ------------------------------------------------------------------ */

const SECRET_PARAMS: &[&str] = &[
    "access_token", "refresh_token", "id_token", "token", "key", "apikey", "api_key", "code", "client_secret", "secret", "password", "pass",
    "sig", "signature", "auth", "authorization", "session", "sessionid", "device_code", "user_code",
];

/// The address with anything secret replaced by `***`.
pub fn redact_url(url: &str) -> String {
    let (base, query) = match url.split_once('?') {
        Some((b, q)) => (b, Some(q)),
        None => (url, None),
    };
    // user:password@host
    let base = match base.split_once("://") {
        Some((scheme, rest)) => {
            let (authority, path) = rest.split_once('/').map(|(a, p)| (a, format!("/{}", p))).unwrap_or((rest, String::new()));
            let authority = authority.rsplit_once('@').map(|(_, h)| format!("***@{}", h)).unwrap_or_else(|| authority.to_string());
            format!("{}://{}{}", scheme, authority, path)
        }
        None => base.to_string(),
    };
    let Some(q) = query else { return base };
    let (q, frag) = q.split_once('#').map(|(a, b)| (a, Some(b))).unwrap_or((q, None));
    let shown: Vec<String> = q
        .split('&')
        .map(|kv| match kv.split_once('=') {
            Some((k, _)) if SECRET_PARAMS.contains(&k.to_ascii_lowercase().as_str()) => format!("{}=***", k),
            _ => kv.to_string(),
        })
        .collect();
    format!("{}?{}{}", base, shown.join("&"), frag.map(|f| format!("#{}", f)).unwrap_or_default())
}

/// Header names, with the value shown only when it is harmless (never a token or key).
pub fn describe_headers(headers: &[(&str, &str)]) -> String {
    const HARMLESS: &[&str] = &["accept", "accept-encoding", "content-type", "user-agent", "range", "if-none-match", "if-modified-since", "cache-control"];
    headers
        .iter()
        .map(|(k, v)| if HARMLESS.contains(&k.to_ascii_lowercase().as_str()) { format!("{}: {}", k, v) } else { format!("{}: ***", k) })
        .collect::<Vec<_>>()
        .join(", ")
}

/* ------------------------------------------------------------------ */
/* Where is it going?                                                  */
/* ------------------------------------------------------------------ */

pub fn human(bytes: u64) -> String {
    const U: [&str; 4] = ["B", "KB", "MB", "GB"];
    let mut v = bytes as f64;
    let mut i = 0;
    while v >= 1024.0 && i < 3 {
        v /= 1024.0;
        i += 1;
    }
    if i == 0 {
        format!("{} B", bytes)
    } else {
        format!("{:.1} {}", v, U[i])
    }
}

/// `host (203.0.113.7:443, https)`: the name, the address it resolved to, the port and whether it is encrypted.
pub fn destination(url: &str) -> String {
    let (scheme, rest) = url.split_once("://").unwrap_or(("http", url));
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    let authority = authority.rsplit_once('@').map(|(_, h)| h).unwrap_or(authority);
    let default_port = if scheme.eq_ignore_ascii_case("https") { 443 } else { 80 };
    let (host, port) = match authority.rsplit_once(':') {
        Some((h, p)) if !h.contains(']') || h.ends_with(']') => (h.trim_matches(|c| c == '[' || c == ']'), p.parse::<u16>().unwrap_or(default_port)),
        _ => (authority.trim_matches(|c| c == '[' || c == ']'), default_port),
    };
    let key = format!("{}:{}", host, port);
    let cached = {
        let l = log().lock().unwrap();
        l.dns.get(&key).filter(|(t, _)| t.elapsed() < Duration::from_secs(300)).map(|(_, a)| a.clone())
    };
    let addr = match cached {
        Some(a) => a,
        None => {
            let a = match (host, port).to_socket_addrs() {
                Ok(mut it) => it.next().map(|s| s.to_string()).unwrap_or_else(|| "no address".into()),
                Err(_) => "name lookup failed".into(),
            };
            let mut l = log().lock().unwrap();
            if l.dns.len() > 500 {
                l.dns.clear();
            }
            l.dns.insert(key, (Instant::now(), a.clone()));
            a
        }
    };
    format!("{} ({}, {})", host, addr, if scheme.eq_ignore_ascii_case("https") { "https" } else { "NOT encrypted" })
}

/* ------------------------------------------------------------------ */
/* One request                                                         */
/* ------------------------------------------------------------------ */

/// Logs the request when it starts and the answer when it ends.
pub struct Trace {
    started: Instant,
    method: String,
    url: String,
    dest: String,
}

impl Trace {
    pub fn begin(method: &str, url: &str, headers: &[(&str, &str)], body: Option<usize>) -> Trace {
        let t = Trace { started: Instant::now(), method: method.to_string(), url: redact_url(url), dest: destination(url) };
        let mut line = format!("[net out] {} {}  to {}", t.method, t.url, t.dest);
        if let Some(n) = body {
            line.push_str(&format!("  sending {}", human(n as u64)));
        }
        if !headers.is_empty() {
            line.push_str(&format!("  headers: {}", describe_headers(headers)));
        }
        push(line);
        t
    }

    /// The answer arrived (status line and headers), with this many bytes of body so far or in all.
    pub fn answered(&self, status: u16, bytes: u64, content_type: &str) {
        let ms = self.started.elapsed().as_millis().max(1) as u64;
        let rate = if bytes > 0 { format!("  {}/s", human(bytes * 1000 / ms)) } else { String::new() };
        let ctype = if content_type.is_empty() { String::new() } else { format!("  {}", content_type) };
        push(format!("[net in ] {} {}  {}{}  in {} ms{}  from {}  for {} {}", status, reason(status), human(bytes), ctype, ms, rate, self.dest, self.method, self.url));
    }

    pub fn failed(&self, error: &str) {
        let ms = self.started.elapsed().as_millis() as u64;
        push(format!("[net err] {} {}  to {}  failed after {} ms: {}", self.method, self.url, self.dest, ms, error));
    }
}

fn reason(status: u16) -> &'static str {
    match status {
        200 => "OK",
        201 => "Created",
        204 => "No Content",
        206 => "Partial Content",
        301 | 302 | 307 | 308 => "Redirect",
        304 => "Not Modified",
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        429 => "Too Many Requests",
        500..=599 => "Server Error",
        _ => "",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secrets_never_show_in_an_address() {
        assert_eq!(redact_url("https://api.example.com/v1/x?access_token=abc&limit=20&key=zzz#top"), "https://api.example.com/v1/x?access_token=***&limit=20&key=***#top");
        assert_eq!(redact_url("https://user:pass@host.test/path"), "https://***@host.test/path");
        assert_eq!(redact_url("https://host.test/a/b"), "https://host.test/a/b");
        assert_eq!(redact_url("https://host.test/a?Token=1&Refresh_Token=2&q=hello"), "https://host.test/a?Token=***&Refresh_Token=***&q=hello");
    }

    #[test]
    fn header_values_are_hidden_unless_harmless() {
        let d = describe_headers(&[("Authorization", "Bearer secret"), ("x-api-key", "k"), ("Accept", "application/json"), ("User-Agent", "Blitz")]);
        assert!(d.contains("Authorization: ***") && d.contains("x-api-key: ***"));
        assert!(d.contains("Accept: application/json") && d.contains("User-Agent: Blitz"));
        assert!(!d.contains("secret") && !d.contains("Bearer"));
    }

    #[test]
    fn the_destination_names_the_host_port_and_encryption() {
        let d = destination("https://localhost:8443/some/path?x=1");
        assert!(d.starts_with("localhost (") && d.contains(":8443") && d.ends_with("https)"), "{}", d);
        let p = destination("http://localhost/");
        assert!(p.contains(":80") && p.contains("NOT encrypted"), "{}", p);
        assert!(destination("https://no-such-host.invalid/").contains("name lookup failed"));
    }

    #[test]
    fn lines_are_kept_in_order_and_can_be_read_from_a_point() {
        let (_, start) = tail(0);
        push("[net out] GET https://a.test/".into());
        push("[net in ] 200 OK".into());
        let (lines, next) = since(start);
        assert_eq!(lines.len(), 2);
        assert!(lines[0].contains("GET https://a.test/") && lines[1].contains("200 OK"));
        assert!(lines[0].starts_with('+'), "time stamp in front: {}", lines[0]);
        assert_eq!(since(next).0.len(), 0);
        assert!(is_net_line(&lines[0]) && !is_net_line("[Render thread/INFO]: Setting user"));
        assert_eq!(human(1536), "1.5 KB");
    }

    #[test]
    fn a_traced_request_logs_both_directions() {
        let (_, start) = tail(0);
        let t = Trace::begin("GET", "https://localhost:9/x?token=SECRET", &[("Authorization", "Bearer SECRET")], None);
        t.answered(200, 2048, "application/json");
        let t2 = Trace::begin("POST", "https://localhost:9/y", &[], Some(10));
        t2.failed("connection refused");
        let all = since(start).0.join("\n");
        assert!(all.contains("[net out] GET https://localhost:9/x?token=***"));
        assert!(all.contains("[net in ] 200 OK  2.0 KB  application/json"));
        assert!(all.contains("[net err] POST https://localhost:9/y") && all.contains("connection refused"));
        assert!(!all.contains("SECRET"), "{}", all);
    }
}
