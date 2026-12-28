//! Small shared helpers: errors, hashing, archives, safe paths, opening things.

use std::fmt;
use std::fs;
use std::io::{self, Read, Write};
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};

use rand::RngCore;
use serde::Deserialize;
use sha1::{Digest, Sha1};

/* ------------------------------------------------------------------ */
/* Error type                                                          */
/* ------------------------------------------------------------------ */

/// An error with a human-readable message and an optional machine-readable code.
#[derive(Debug, Clone)]
pub struct Error {
    pub msg: String,
    pub code: String,
}

impl Error {
    pub fn new(msg: impl Into<String>) -> Self {
        Error { msg: msg.into(), code: String::new() }
    }
    pub fn coded(code: &str, msg: impl Into<String>) -> Self {
        Error { msg: msg.into(), code: code.to_string() }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.msg)
    }
}

impl std::error::Error for Error {}

impl From<io::Error> for Error {
    fn from(e: io::Error) -> Self {
        Error::new(e.to_string())
    }
}
impl From<serde_json::Error> for Error {
    fn from(e: serde_json::Error) -> Self {
        Error::new(e.to_string())
    }
}
impl From<zip::result::ZipError> for Error {
    fn from(e: zip::result::ZipError) -> Self {
        Error::new(e.to_string())
    }
}
impl From<String> for Error {
    fn from(e: String) -> Self {
        Error::new(e)
    }
}
impl From<&str> for Error {
    fn from(e: &str) -> Self {
        Error::new(e)
    }
}

pub type Result<T> = std::result::Result<T, Error>;

/* ------------------------------------------------------------------ */
/* serde helpers                                                       */
/* ------------------------------------------------------------------ */

pub fn is_zero(v: &i64) -> bool {
    *v == 0
}
pub fn is_false(v: &bool) -> bool {
    !*v
}
pub fn is_true(v: &bool) -> bool {
    *v
}

/// Treat a JSON `null` like a missing value.
pub fn null_default<'de, D, T>(d: D) -> std::result::Result<T, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Default + serde::Deserialize<'de>,
{
    Ok(Option::<T>::deserialize(d)?.unwrap_or_default())
}

/* ------------------------------------------------------------------ */
/* Strings and ids                                                     */
/* ------------------------------------------------------------------ */

pub fn rand_hex(n: usize) -> String {
    let mut b = vec![0u8; n];
    rand::thread_rng().fill_bytes(&mut b);
    hex::encode(b)
}

pub fn slug(s: &str) -> String {
    let mut out = String::new();
    let mut last_dash = false;
    for ch in s.to_lowercase().chars() {
        if ch.is_ascii_lowercase() || ch.is_ascii_digit() {
            out.push(ch);
            last_dash = false;
        } else if !last_dash {
            out.push('-');
            last_dash = true;
        }
    }
    let mut t = out.trim_matches('-').to_string();
    if t.len() > 30 {
        t.truncate(30);
        t = t.trim_matches('-').to_string();
    }
    if t.is_empty() {
        "instance".to_string()
    } else {
        t
    }
}

/// `^[a-z0-9][a-z0-9-]{0,60}$`
pub fn valid_id(id: &str) -> bool {
    let b = id.as_bytes();
    if b.is_empty() || b.len() > 61 {
        return false;
    }
    if !(b[0].is_ascii_lowercase() || b[0].is_ascii_digit()) {
        return false;
    }
    b.iter().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || *c == b'-')
}

/// A Modrinth project/version id: letters and digits only.
pub fn valid_token(s: &str) -> bool {
    !s.is_empty() && s.len() <= 40 && s.chars().all(|c| c.is_ascii_alphanumeric())
}

/// `^[a-z0-9-]{1,40}$`
pub fn valid_category(s: &str) -> bool {
    !s.is_empty() && s.len() <= 40 && s.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

/// `^[A-Za-z0-9._+()\[\] -]{1,200}\.jar$` and no path tricks.
pub fn valid_mod_file(name: &str) -> bool {
    if !name.ends_with(".jar") || name.contains("..") {
        return false;
    }
    let stem = &name[..name.len() - 4];
    if stem.is_empty() || stem.len() > 200 {
        return false;
    }
    stem.chars().all(|c| c.is_ascii_alphanumeric() || "._+()[] -".contains(c))
}

/// A texture pack file name: `...\.zip`, simple characters, no path tricks.
pub fn valid_pack_file(name: &str) -> bool {
    if !name.to_lowercase().ends_with(".zip") || name.contains("..") {
        return false;
    }
    let stem = &name[..name.len() - 4];
    if stem.is_empty() || stem.len() > 200 {
        return false;
    }
    stem.chars().all(|c| c.is_ascii_alphanumeric() || "._+()[] -'!&,".contains(c))
}

/// `^[A-Za-z0-9_]{3,16}$`
pub fn valid_player_name(s: &str) -> bool {
    (3..=16).contains(&s.len()) && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// `^[0-9a-fA-F-]{8,64}$`
pub fn valid_cape_id(s: &str) -> bool {
    (8..=64).contains(&s.len()) && s.chars().all(|c| c.is_ascii_hexdigit() || c == '-')
}

pub fn url_encode(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b == b'-' || b == b'_' || b == b'.' || b == b'~' {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{:02X}", b));
        }
    }
    out
}

/// The host of an https URL, or None for anything else (or anything with userinfo or a port).
pub fn https_host(u: &str) -> Option<&str> {
    let rest = u.strip_prefix("https://")?;
    let end = rest.find(|c: char| c == '/' || c == '?' || c == '#').unwrap_or(rest.len());
    let auth = &rest[..end];
    if auth.is_empty() || auth.contains('@') || auth.contains('\\') || auth.contains(':') {
        return None;
    }
    Some(auth)
}

pub fn first_non_empty(items: &[&str]) -> String {
    for s in items {
        if !s.is_empty() {
            return s.to_string();
        }
    }
    String::new()
}

/* ------------------------------------------------------------------ */
/* Paths and files                                                     */
/* ------------------------------------------------------------------ */

/// Join `name` onto `root`, refusing anything that would land outside it.
pub fn safe_join(root: &Path, name: &str) -> Result<PathBuf> {
    let mut p = root.to_path_buf();
    let mut depth = 0usize;
    for c in Path::new(name).components() {
        match c {
            Component::Normal(s) => {
                p.push(s);
                depth += 1;
            }
            Component::CurDir => {}
            Component::ParentDir => {
                if depth == 0 {
                    return Err(Error::new(format!("unsafe path in archive: {}", name)));
                }
                p.pop();
                depth -= 1;
            }
            _ => return Err(Error::new(format!("unsafe path in archive: {}", name))),
        }
    }
    Ok(p)
}

pub fn exists(p: &Path) -> bool {
    p.exists()
}

pub fn file_sha1(p: &Path) -> io::Result<String> {
    let mut f = fs::File::open(p)?;
    let mut h = Sha1::new();
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(hex::encode(h.finalize()))
}

/// Is there already a good copy of the file at `p`?
pub fn file_ok(p: &Path, size: i64, sum: &str) -> bool {
    let md = match fs::metadata(p) {
        Ok(m) => m,
        Err(_) => return false,
    };
    if md.is_dir() {
        return false;
    }
    if size > 0 {
        return md.len() as i64 == size;
    }
    if !sum.is_empty() {
        return match file_sha1(p) {
            Ok(s) => s.eq_ignore_ascii_case(sum),
            Err(_) => false,
        };
    }
    md.len() > 0
}

pub fn copy_file(src: &Path, dst: &Path) -> Result<()> {
    if let Some(parent) = dst.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::copy(src, dst)?;
    Ok(())
}

pub fn copy_tree(src: &Path, dst: &Path) -> Result<()> {
    fs::create_dir_all(dst)?;
    for entry in fs::read_dir(src)? {
        let entry = entry?;
        let ft = entry.file_type()?;
        let target = dst.join(entry.file_name());
        if ft.is_dir() {
            copy_tree(&entry.path(), &target)?;
        } else if ft.is_file() {
            fs::copy(entry.path(), &target)?;
        }
        // links and special files are skipped
    }
    Ok(())
}

#[cfg(unix)]
pub fn set_mode(p: &Path, mode: u32) {
    use std::os::unix::fs::PermissionsExt;
    let _ = fs::set_permissions(p, fs::Permissions::from_mode(mode));
}
#[cfg(not(unix))]
pub fn set_mode(_p: &Path, _mode: u32) {}

/// Make a file runnable (owner may execute) without touching its other permissions.
#[cfg(unix)]
pub fn set_mode_exec(p: &Path) {
    use std::os::unix::fs::PermissionsExt;
    if let Ok(m) = fs::metadata(p) {
        let mode = m.permissions().mode();
        if mode & 0o100 == 0 {
            let _ = fs::set_permissions(p, fs::Permissions::from_mode(mode | 0o755));
        }
    }
}
#[cfg(not(unix))]
pub fn set_mode_exec(_p: &Path) {}

pub fn write_private(p: &Path, data: &[u8]) -> io::Result<()> {
    fs::write(p, data)?;
    set_mode(p, 0o600);
    Ok(())
}

/* ------------------------------------------------------------------ */
/* Archives                                                            */
/* ------------------------------------------------------------------ */

pub fn extract_zip(src: &Path, dst: &Path) -> Result<()> {
    let mut zr = zip::ZipArchive::new(fs::File::open(src)?)?;
    for i in 0..zr.len() {
        let mut f = zr.by_index(i)?;
        let name = f.name().to_string();
        let mode = f.unix_mode();
        let is_dir = f.is_dir();
        let p = safe_join(dst, &name)?;
        if is_dir {
            fs::create_dir_all(&p)?;
            continue;
        }
        if let Some(parent) = p.parent() {
            fs::create_dir_all(parent)?;
        }
        let mut out = fs::File::create(&p)?;
        io::copy(&mut f, &mut out)?;
        out.flush()?;
        drop(out);
        if let Some(m) = mode {
            set_mode(&p, (m & 0o777) | 0o600);
        }
    }
    Ok(())
}

pub fn extract_targz(src: &Path, dst: &Path) -> Result<()> {
    let f = fs::File::open(src)?;
    let gz = flate2::read::GzDecoder::new(f);
    let mut ar = tar::Archive::new(gz);
    for entry in ar.entries()? {
        let mut entry = entry?;
        let name = entry.path()?.to_string_lossy().to_string();
        let p = safe_join(dst, &name)?;
        let et = entry.header().entry_type();
        if et.is_dir() {
            fs::create_dir_all(&p)?;
        } else if et.is_file() {
            if let Some(parent) = p.parent() {
                fs::create_dir_all(parent)?;
            }
            let mode = entry.header().mode().unwrap_or(0o644);
            let mut out = fs::File::create(&p)?;
            io::copy(&mut entry, &mut out)?;
            out.flush()?;
            drop(out);
            set_mode(&p, (mode & 0o777) | 0o600);
        } else if et.is_symlink() {
            let link: PathBuf = match entry.link_name()? {
                Some(l) => l.into_owned(),
                None => continue,
            };
            let parent_rel = Path::new(&name).parent().map(|x| x.to_path_buf()).unwrap_or_default();
            let target_rel = parent_rel.join(&link);
            safe_join(dst, &target_rel.to_string_lossy())?;
            if let Some(parent) = p.parent() {
                fs::create_dir_all(parent)?;
            }
            #[cfg(unix)]
            {
                let _ = std::os::unix::fs::symlink(&link, &p);
            }
        }
    }
    Ok(())
}

/* ------------------------------------------------------------------ */
/* Opening things with the desktop                                     */
/* ------------------------------------------------------------------ */

fn spawn_detached(prog: &str, args: &[&str]) {
    let _ = Command::new(prog)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
}

pub fn open_folder(dir: &Path) {
    let d = dir.to_string_lossy().to_string();
    if cfg!(target_os = "windows") {
        spawn_detached("explorer", &[&d]);
    } else if cfg!(target_os = "macos") {
        spawn_detached("open", &[&d]);
    } else {
        spawn_detached("xdg-open", &[&d]);
    }
}

pub fn open_url(u: &str) {
    crate::netlog::push(format!("[net out] opening {} in your web browser (the launcher itself sends nothing to it)", crate::netlog::redact_url(u)));
    if cfg!(target_os = "windows") {
        spawn_detached("rundll32", &["url.dll,FileProtocolHandler", u]);
    } else if cfg!(target_os = "macos") {
        spawn_detached("open", &[u]);
    } else {
        spawn_detached("xdg-open", &[u]);
    }
}

/// Only these sites may be opened from inside the launcher.
pub fn open_allowed_url(u: &str) -> Result<()> {
    const HOSTS: [&str; 6] = [
        "modrinth.com",
        "www.modrinth.com",
        "curseforge.com",
        "www.curseforge.com",
        "planetminecraft.com",
        "www.planetminecraft.com",
    ];
    match https_host(u) {
        Some(h) if HOSTS.contains(&h) => {
            open_url(u);
            Ok(())
        }
        _ => Err(Error::new("That address can't be opened from here.")),
    }
}

/// The Microsoft sign-in page may also be opened automatically.
pub fn open_verify_url(u: &str) {
    const HOSTS: [&str; 4] = ["microsoft.com", "www.microsoft.com", "login.microsoftonline.com", "login.live.com"];
    if let Some(h) = https_host(u) {
        if HOSTS.contains(&h) {
            open_url(u);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slugs() {
        assert_eq!(slug("My Survival World!"), "my-survival-world");
        assert_eq!(slug("***"), "instance");
        assert!(slug(&"a".repeat(80)).len() <= 30);
    }

    #[test]
    fn ids() {
        assert!(valid_id("fabric-1-21-ab12"));
        assert!(!valid_id("../etc"));
        assert!(!valid_id("-x"));
        assert!(!valid_id(""));
    }

    #[test]
    fn mod_files() {
        assert!(valid_mod_file("sodium-fabric-0.5.jar"));
        assert!(valid_mod_file("a+b (1) [x].jar"));
        assert!(!valid_mod_file("../evil.jar"));
        assert!(!valid_mod_file("evil.exe"));
        assert!(!valid_mod_file(".jar"));
    }

    #[test]
    fn joins() {
        let root = Path::new("/tmp/x");
        assert!(safe_join(root, "a/b.txt").is_ok());
        assert!(safe_join(root, "../b.txt").is_err());
        assert!(safe_join(root, "/etc/passwd").is_err());
        assert_eq!(safe_join(root, "a/../b").unwrap(), PathBuf::from("/tmp/x/b"));
    }

    #[test]
    fn hosts() {
        assert_eq!(https_host("https://modrinth.com/mod/x"), Some("modrinth.com"));
        assert_eq!(https_host("https://modrinth.com@evil.com/"), None);
        assert_eq!(https_host("http://modrinth.com/"), None);
    }
}

/// How much memory this computer has, in MB (a safe guess if the system will not say).
pub fn total_ram_mb() -> i64 {
    static RAM: std::sync::OnceLock<i64> = std::sync::OnceLock::new();
    *RAM.get_or_init(|| detect_ram_mb().filter(|m| *m >= 512).unwrap_or(16384))
}

#[cfg(target_os = "linux")]
fn detect_ram_mb() -> Option<i64> {
    let t = fs::read_to_string("/proc/meminfo").ok()?;
    let kb: i64 = t.lines().find(|l| l.starts_with("MemTotal:"))?.split_whitespace().nth(1)?.parse().ok()?;
    Some(kb / 1024)
}

#[cfg(target_os = "macos")]
fn detect_ram_mb() -> Option<i64> {
    let out = std::process::Command::new("sysctl").args(["-n", "hw.memsize"]).output().ok()?;
    let bytes: i64 = String::from_utf8_lossy(&out.stdout).trim().parse().ok()?;
    Some(bytes / 1024 / 1024)
}

#[cfg(windows)]
fn detect_ram_mb() -> Option<i64> {
    #[repr(C)]
    struct MemoryStatusEx {
        length: u32,
        load: u32,
        total_phys: u64,
        avail_phys: u64,
        total_page: u64,
        avail_page: u64,
        total_virtual: u64,
        avail_virtual: u64,
        avail_ext_virtual: u64,
    }
    extern "system" {
        fn GlobalMemoryStatusEx(buf: *mut MemoryStatusEx) -> i32;
    }
    let mut m = MemoryStatusEx {
        length: std::mem::size_of::<MemoryStatusEx>() as u32,
        load: 0,
        total_phys: 0,
        avail_phys: 0,
        total_page: 0,
        avail_page: 0,
        total_virtual: 0,
        avail_virtual: 0,
        avail_ext_virtual: 0,
    };
    // SAFETY: the struct has the layout Windows documents and `length` is set.
    if unsafe { GlobalMemoryStatusEx(&mut m) } == 0 {
        return None;
    }
    Some((m.total_phys / 1024 / 1024) as i64)
}

#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
fn detect_ram_mb() -> Option<i64> {
    None
}

/// A memory choice made valid: 0 stays 0 (no limit), anything else is between 512 MB and all of this
/// computer's memory.
pub fn clamp_memory(mb: i64) -> i64 {
    if mb <= 0 {
        0
    } else {
        mb.clamp(512, total_ram_mb().max(512))
    }
}

#[cfg(test)]
mod memory_tests {
    use super::*;

    #[test]
    fn memory_choices_are_kept_inside_what_the_computer_has() {
        let total = total_ram_mb();
        assert!(total >= 512);
        assert_eq!(clamp_memory(0), 0, "0 is unlimited and stays unlimited");
        assert_eq!(clamp_memory(-5), 0);
        assert_eq!(clamp_memory(100), 512, "too small is raised to the smallest custom amount");
        assert_eq!(clamp_memory(4096.min(total)), 4096.min(total));
        assert_eq!(clamp_memory(total * 1000), total, "typing far too much is brought back to all of it");
    }
}
