//! Blocking HTTP helpers (ureq + rustls).

use std::fs;
use std::io::{Read, Write};
use std::path::Path;
use std::sync::OnceLock;
use std::time::Duration;

use serde::de::DeserializeOwned;
use sha1::{Digest, Sha1};

use crate::netlog::{self, Trace};
use crate::util::{self, Error, Result};

pub const USER_AGENT: &str = "BlitzLauncher/0.3";

fn download_agent() -> &'static ureq::Agent {
    static A: OnceLock<ureq::Agent> = OnceLock::new();
    A.get_or_init(|| {
        ureq::AgentBuilder::new()
            .user_agent(USER_AGENT)
            .timeout_connect(Duration::from_secs(20))
            .timeout_read(Duration::from_secs(60))
            .build()
    })
}

/// Agent for sign-in and profile calls: everything must finish within 30 seconds.
pub fn auth_agent() -> &'static ureq::Agent {
    static A: OnceLock<ureq::Agent> = OnceLock::new();
    A.get_or_init(|| ureq::AgentBuilder::new().user_agent(USER_AGENT).timeout(Duration::from_secs(30)).build())
}

pub struct Resp {
    pub status: u16,
    pub body: Vec<u8>,
}

fn read_resp(r: ureq::Response, limit: u64, trace: &Trace) -> Resp {
    let status = r.status();
    let ctype = r.header("content-type").unwrap_or("").to_string();
    let mut body = Vec::new();
    let _ = r.into_reader().take(limit).read_to_end(&mut body);
    trace.answered(status, body.len() as u64, &ctype);
    Resp { status, body }
}

fn finish(res: std::result::Result<ureq::Response, ureq::Error>, limit: u64, trace: &Trace) -> Result<Resp> {
    match res {
        Ok(r) => Ok(read_resp(r, limit, trace)),
        Err(ureq::Error::Status(_, r)) => Ok(read_resp(r, limit, trace)),
        Err(e) => {
            trace.failed(&e.to_string());
            Err(Error::new(e.to_string()))
        }
    }
}

/// Send one request and return the status and body, whatever the status is.
/// Only transport problems (no network, TLS, timeouts) are errors.
pub fn request(
    agent: &ureq::Agent,
    method: &str,
    url: &str,
    headers: &[(&str, &str)],
    body: Option<&[u8]>,
) -> Result<Resp> {
    let trace = Trace::begin(method, url, headers, body.map(|b| b.len()));
    let mut req = agent.request(method, url);
    for (k, v) in headers {
        req = req.set(k, v);
    }
    let res = match body {
        Some(b) => req.send_bytes(b),
        None => req.call(),
    };
    finish(res, 4 << 20, &trace)
}

/// GET that returns the status and body whatever the status is (only transport problems are errors).
pub fn get_any(url: &str, headers: &[(&str, &str)]) -> Result<Resp> {
    request(download_agent(), "GET", url, headers, None)
}

/// GET that must answer 200.
pub fn get_bytes(url: &str) -> Result<Vec<u8>> {
    let r = request(download_agent(), "GET", url, &[], None)?;
    if r.status != 200 {
        return Err(Error::new(format!("GET {}: HTTP {}", url, r.status)));
    }
    Ok(r.body)
}

pub fn get_json<T: DeserializeOwned>(url: &str) -> Result<T> {
    let b = get_bytes(url)?;
    Ok(serde_json::from_slice(&b)?)
}

/// GET JSON with extra request headers (an API key, for instance).
pub fn get_json_with<T: DeserializeOwned>(url: &str, headers: &[(&str, &str)]) -> Result<T> {
    let r = request(download_agent(), "GET", url, headers, None)?;
    match r.status {
        200 => Ok(serde_json::from_slice(&r.body)?),
        401 | 403 => Err(Error::new(format!("the site refused the request (HTTP {}); the API key may be missing or wrong", r.status))),
        429 => Err(Error::new("too many requests, try again in a minute")),
        s => Err(Error::new(format!("HTTP {}", s))),
    }
}

/// GET with a cap on the size of the answer (used for images).
pub fn get_limited(url: &str, limit: u64) -> Result<Vec<u8>> {
    let trace = Trace::begin("GET", url, &[], None);
    let r = match download_agent().get(url).call() {
        Ok(r) => r,
        Err(ureq::Error::Status(c, r)) => {
            trace.answered(c, 0, r.header("content-type").unwrap_or(""));
            return Err(Error::new(format!("GET {}: HTTP {}", url, c)));
        }
        Err(e) => {
            trace.failed(&e.to_string());
            return Err(Error::new(e.to_string()));
        }
    };
    let r = read_resp(r, limit, &trace);
    Ok(r.body)
}

/// Stream a download to `tmp`, checking its SHA-1 when one is given.
fn download_to(url: &str, tmp: &Path, sum: &str, headers: &[(&str, &str)]) -> Result<()> {
    let trace = Trace::begin("GET", url, headers, None);
    let mut req = download_agent().get(url);
    for (k, v) in headers {
        req = req.set(k, v);
    }
    let resp = match req.call() {
        Ok(r) => r,
        Err(ureq::Error::Status(c, r)) => {
            trace.answered(c, 0, r.header("content-type").unwrap_or(""));
            return Err(Error::new(format!("GET {}: HTTP {}", url, c)));
        }
        Err(e) => {
            trace.failed(&e.to_string());
            return Err(Error::new(e.to_string()));
        }
    };
    let status = resp.status();
    let ctype = resp.header("content-type").unwrap_or("").to_string();
    let mut rd = resp.into_reader();
    let mut f = fs::File::create(tmp)?;
    let mut h = Sha1::new();
    let mut buf = vec![0u8; 64 * 1024];
    let mut total = 0u64;
    loop {
        let n = match rd.read(&mut buf) {
            Ok(n) => n,
            Err(e) => {
                trace.failed(&format!("the download broke off after {}: {}", netlog::human(total), e));
                return Err(e.into());
            }
        };
        if n == 0 {
            break;
        }
        total += n as u64;
        h.update(&buf[..n]);
        f.write_all(&buf[..n])?;
    }
    f.flush()?;
    drop(f);
    trace.answered(status, total, &ctype);
    if !sum.is_empty() && !hex::encode(h.finalize()).eq_ignore_ascii_case(sum) {
        netlog::push(format!("[net err] checksum of {} did not match", netlog::redact_url(url)));
        return Err(Error::new(format!("checksum mismatch downloading {}", url)));
    }
    Ok(())
}

/// Download `url` to `dest` unless a good copy is already there. Retries three times.
pub fn fetch(url: &str, dest: &Path, size: i64, sum: &str) -> Result<()> {
    fetch_with(url, dest, size, sum, &[])
}

/// Like `fetch`, with extra request headers.
pub fn fetch_with(url: &str, dest: &Path, size: i64, sum: &str, headers: &[(&str, &str)]) -> Result<()> {
    if util::file_ok(dest, size, sum) {
        return Ok(());
    }
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent)?;
    }
    let mut tmp_name = dest.as_os_str().to_os_string();
    tmp_name.push(".part");
    let tmp = std::path::PathBuf::from(tmp_name);
    let mut last: Option<Error> = None;
    for attempt in 0..3u64 {
        if attempt > 0 {
            std::thread::sleep(Duration::from_secs(attempt));
        }
        match download_to(url, &tmp, sum, headers) {
            Ok(()) => {
                fs::rename(&tmp, dest)?;
                return Ok(());
            }
            Err(e) => {
                let _ = fs::remove_file(&tmp);
                last = Some(e);
            }
        }
    }
    Err(last.unwrap_or_else(|| Error::new("download failed")))
}

pub fn form_body(pairs: &[(&str, &str)]) -> String {
    pairs
        .iter()
        .map(|(k, v)| format!("{}={}", util::url_encode(k), util::url_encode(v)))
        .collect::<Vec<_>>()
        .join("&")
}
