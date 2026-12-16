//! Self-update from GitHub Releases.
//!
//! The launcher asks `releases/latest` of its repository for a newer version, downloads the
//! build for this system (`blitz-launcher-linux-<arch>.tar.gz`, or `blitz-launcher-windows-x86_64.zip`
//! on Windows), checks its SHA-256 and that it runs, and
//! keeps it in its own data folder (`updates/`). It never overwrites the installed program, so it
//! works wherever the launcher is installed, even in a read-only place. The next start (or the
//! "Restart now" button) jumps into the newer build.
//!
//! Which repository: `BLITZ_UPDATE_REPO` in the environment (`owner/name`), else the value baked
//! in at build time (the release workflow bakes in the repository it runs in), else the
//! `repository` field of Cargo.toml. With none of them, updating is off.

use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::app::App;
use crate::http;
use crate::util::{Error, Result};

/// The version this program is. The release workflow sets BLITZ_VERSION from the tag.
pub const VERSION: &str = match option_env!("BLITZ_VERSION") {
    Some(v) => v,
    None => env!("CARGO_PKG_VERSION"),
};

/// How often the launcher looks for a new release while it is open.
const CHECK_EVERY: Duration = Duration::from_secs(6 * 60 * 60);

/// Base name of the program, used for the files kept in the data folder.
const BINARY: &str = "blitz-launcher";

/// File name of the program inside the release archive.
const PROGRAM: &str = if cfg!(windows) { "blitz-launcher.exe" } else { "blitz-launcher" };

/* ------------------------------------------------------------------ */
/* Which repository, which version                                      */
/* ------------------------------------------------------------------ */

/// `owner/name` from `owner/name` or any GitHub URL of the repository.
pub fn parse_repo(s: &str) -> Option<String> {
    let mut t = s.trim();
    for p in ["https://github.com/", "http://github.com/", "git@github.com:", "github.com/"] {
        if let Some(r) = t.strip_prefix(p) {
            t = r;
            break;
        }
    }
    let t = t.trim_end_matches('/');
    let t = t.strip_suffix(".git").unwrap_or(t);
    let mut it = t.split('/');
    let (owner, name) = (it.next()?, it.next()?);
    if it.next().is_some() {
        return None;
    }
    let ok = |p: &str| !p.is_empty() && p.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'));
    if ok(owner) && ok(name) {
        Some(format!("{}/{}", owner, name))
    } else {
        None
    }
}

/// The repository to look for releases in, if any.
pub fn repo() -> Option<String> {
    let raw = std::env::var("BLITZ_UPDATE_REPO")
        .ok()
        .or_else(|| option_env!("BLITZ_UPDATE_REPO").map(String::from))
        .unwrap_or_else(|| env!("CARGO_PKG_REPOSITORY").to_string());
    parse_repo(&raw)
}

pub(crate) fn api_base() -> String {
    std::env::var("BLITZ_UPDATE_API").unwrap_or_else(|_| "https://api.github.com".to_string())
}

fn parse_version(s: &str) -> Vec<u64> {
    s.trim().trim_start_matches(['v', 'V']).split(['.', '-', '+']).map_while(|p| p.parse::<u64>().ok()).collect()
}

/// Is version `a` newer than `b`? (`v0.4.0`, `0.4`, `0.4.0-rc1` all work; missing parts are 0.)
pub fn newer(a: &str, b: &str) -> bool {
    let (x, y) = (parse_version(a), parse_version(b));
    for i in 0..x.len().max(y.len()) {
        let (p, q) = (x.get(i).copied().unwrap_or(0), y.get(i).copied().unwrap_or(0));
        if p != q {
            return p > q;
        }
    }
    false
}

/// The release archive for this machine.
fn asset_name() -> Option<String> {
    if cfg!(target_os = "windows") {
        return if cfg!(target_arch = "x86_64") { Some("blitz-launcher-windows-x86_64.zip".to_string()) } else { None };
    }
    if !cfg!(target_os = "linux") {
        return None;
    }
    if cfg!(target_arch = "x86_64") {
        Some("blitz-launcher-linux-x86_64.tar.gz".to_string())
    } else if cfg!(target_arch = "aarch64") {
        Some("blitz-launcher-linux-aarch64.tar.gz".to_string())
    } else {
        None
    }
}

/* ------------------------------------------------------------------ */
/* Reading a release                                                    */
/* ------------------------------------------------------------------ */

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
    #[serde(default)]
    assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct Asset {
    name: String,
    browser_download_url: String,
    #[serde(default)]
    digest: Option<String>,
}

/// A newer release that can be installed.
#[derive(Debug, PartialEq)]
struct Found {
    version: String,
    url: String,
    /// SHA-256 straight from the release (the `digest` field), if it has one.
    sha256: Option<String>,
    /// Where a `.sha256` file for the archive can be fetched, if the release has one.
    sha256_url: Option<String>,
}

fn is_sha256(s: &str) -> bool {
    s.len() == 64 && s.chars().all(|c| c.is_ascii_hexdigit())
}

/// Decide whether `rel` holds something newer than `current` for the archive `name`.
fn choose(rel: &Release, name: &str, current: &str) -> Result<Option<Found>> {
    if rel.draft || rel.prerelease {
        return Ok(None);
    }
    let version = rel.tag_name.trim_start_matches(['v', 'V']).to_string();
    // the version becomes part of a file name: keep it plain
    if version.is_empty() || !version.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '+')) {
        return Err(Error::new(format!("the release name \"{}\" is not a version number", rel.tag_name)));
    }
    if !newer(&version, current) {
        return Ok(None);
    }
    let asset = rel
        .assets
        .iter()
        .find(|a| a.name == name)
        .ok_or_else(|| Error::new(format!("release {} has no {} file", rel.tag_name, name)))?;
    let sha256 = asset.digest.as_deref().and_then(|d| d.strip_prefix("sha256:")).filter(|d| is_sha256(d)).map(|d| d.to_lowercase());
    let sidecar = format!("{}.sha256", name);
    let sha256_url = rel.assets.iter().find(|a| a.name == sidecar).map(|a| a.browser_download_url.clone());
    Ok(Some(Found { version, url: asset.browser_download_url.clone(), sha256, sha256_url }))
}

/* ------------------------------------------------------------------ */
/* Installing                                                           */
/* ------------------------------------------------------------------ */

#[derive(Serialize, Deserialize)]
struct Current {
    version: String,
    file: String,
}

fn updates_dir(root: &Path) -> PathBuf {
    root.join("updates")
}

fn read_current(root: &Path) -> Option<Current> {
    let b = fs::read(updates_dir(root).join("current.json")).ok()?;
    serde_json::from_slice(&b).ok()
}

/// The program inside a release archive (a .tar.gz on Linux, a .zip on Windows).
#[cfg(not(windows))]
fn read_program(archive: &[u8]) -> Result<Option<Vec<u8>>> {
    let mut ar = tar::Archive::new(flate2::read::GzDecoder::new(archive));
    for e in ar.entries()? {
        let mut e = e?;
        let is_it = e.header().entry_type().is_file() && e.path()?.file_name().map_or(false, |n| n == PROGRAM);
        if is_it {
            let mut buf = Vec::new();
            e.read_to_end(&mut buf)?;
            return Ok(Some(buf));
        }
    }
    Ok(None)
}

#[cfg(windows)]
fn read_program(archive: &[u8]) -> Result<Option<Vec<u8>>> {
    let mut zr = zip::ZipArchive::new(std::io::Cursor::new(archive))?;
    for i in 0..zr.len() {
        let mut f = zr.by_index(i)?;
        let is_it = f.is_file() && Path::new(f.name()).file_name().map_or(false, |n| n == PROGRAM);
        if is_it {
            let mut buf = Vec::new();
            f.read_to_end(&mut buf)?;
            return Ok(Some(buf));
        }
    }
    Ok(None)
}

/// Unpack the archive, check it, and make it the version to jump to.
/// `run_check` runs the new program with `--version` first, to be sure it works here.
fn stage(root: &Path, version: &str, archive: &[u8], sha256: Option<&str>, run_check: bool) -> Result<()> {
    if let Some(want) = sha256 {
        let got = hex::encode(Sha256::digest(archive));
        if !got.eq_ignore_ascii_case(want) {
            return Err(Error::new("the downloaded update is damaged (checksum does not match)"));
        }
    }
    let program = read_program(archive)?.ok_or_else(|| Error::new("the update does not contain the launcher program"))?;
    if program.is_empty() {
        return Err(Error::new("the update contains an empty program"));
    }
    let dir = updates_dir(root);
    fs::create_dir_all(&dir)?;
    // (Windows only runs files that end in .exe)
    let tmp = dir.join(format!(".{}-{}.tmp{}", BINARY, version, std::env::consts::EXE_SUFFIX));
    fs::write(&tmp, &program)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&tmp, fs::Permissions::from_mode(0o755))?;
    }
    if run_check {
        let out = Command::new(&tmp).arg("--version").output();
        let said = out.as_ref().ok().filter(|o| o.status.success()).map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string());
        if said.as_deref() != Some(&format!("Blitz Launcher {}", version)) {
            let _ = fs::remove_file(&tmp);
            return Err(Error::new("the downloaded update does not run on this computer"));
        }
    }
    let file = format!("{}-{}{}", BINARY, version, std::env::consts::EXE_SUFFIX);
    fs::rename(&tmp, dir.join(&file))?;
    let cur = serde_json::to_vec(&Current { version: version.to_string(), file: file.clone() })?;
    let cur_tmp = dir.join(".current.json.tmp");
    fs::write(&cur_tmp, cur)?;
    fs::rename(&cur_tmp, dir.join("current.json"))?;
    // older downloads are no longer needed (but never the one that is running right now)
    let running = std::env::current_exe().ok().and_then(|p| p.file_name().map(|n| n.to_string_lossy().to_string()));
    if let Ok(rd) = fs::read_dir(&dir) {
        for e in rd.flatten() {
            let n = e.file_name().to_string_lossy().to_string();
            if n.starts_with(&format!("{}-", BINARY)) && n != file && Some(&n) != running.as_ref() {
                let _ = fs::remove_file(e.path());
            }
        }
    }
    Ok(())
}

/// What a check found.
#[derive(Debug, PartialEq)]
enum Outcome {
    UpToDate,
    /// A newer version is installed in the data folder and waits for a restart.
    Ready(String),
}

/// Look for a newer release of `repo` and install it. `run_check` as in `stage`.
fn check_and_stage(root: &Path, repo: &str, current: &str, api: &str, run_check: bool) -> Result<Outcome> {
    let name = asset_name().ok_or_else(|| Error::new("updating itself is only available on Linux and Windows"))?;
    let rel: Release = http::get_json(&format!("{}/repos/{}/releases/latest", api, repo))?;
    let Some(found) = choose(&rel, &name, current)? else {
        return Ok(Outcome::UpToDate);
    };
    // already installed by an earlier check (and waiting for a restart)?
    if read_current(root).map_or(false, |c| c.version == found.version && updates_dir(root).join(&c.file).is_file()) {
        return Ok(Outcome::Ready(found.version));
    }
    let mut sha = found.sha256.clone();
    if sha.is_none() {
        if let Some(u) = &found.sha256_url {
            if let Ok(b) = http::get_bytes(u) {
                sha = String::from_utf8_lossy(&b).split_whitespace().next().filter(|s| is_sha256(s)).map(|s| s.to_lowercase());
            }
        }
    }
    let dir = updates_dir(root);
    fs::create_dir_all(&dir)?;
    let archive = dir.join(format!(".download-{}.tar.gz", found.version));
    let _ = fs::remove_file(&archive);
    http::fetch(&found.url, &archive, 0, "")?;
    let bytes = fs::read(&archive);
    let _ = fs::remove_file(&archive);
    stage(root, &found.version, &bytes?, sha.as_deref(), run_check)?;
    Ok(Outcome::Ready(found.version))
}

/* ------------------------------------------------------------------ */
/* Starting a newer version                                             */
/* ------------------------------------------------------------------ */

/// The newer program downloaded earlier, if this start should become it.
fn jump_target(root: &Path) -> Option<PathBuf> {
    if std::env::var_os("BLITZ_JUMPED").is_some() || std::env::var_os("BLITZ_NO_JUMP").is_some() {
        return None;
    }
    let cur = read_current(root)?;
    if !newer(&cur.version, VERSION) {
        return None;
    }
    let path = updates_dir(root).join(&cur.file);
    path.is_file().then_some(path)
}

/// Called first thing at startup: if a newer version was downloaded earlier, become it.
pub fn maybe_jump(root: &Path) {
    let Some(path) = jump_target(root) else { return };
    // set so that the new program does not look for yet another one (no loops)
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        std::env::set_var("BLITZ_JUMPED", "1");
        let err = Command::new(&path).args(std::env::args_os().skip(1)).exec();
        eprintln!("could not start the updated launcher {}: {}", path.display(), err);
        std::env::remove_var("BLITZ_JUMPED");
    }
    #[cfg(not(unix))]
    {
        // there is no exec here: start the newer program and end this one
        match Command::new(&path).args(std::env::args_os().skip(1)).env("BLITZ_JUMPED", "1").spawn() {
            Ok(_) => std::process::exit(0),
            Err(e) => eprintln!("could not start the updated launcher {}: {}", path.display(), e),
        }
    }
}

/// Restart into the newer version. Only returns (with the reason) if that failed.
pub fn restart(root: &Path) -> Option<String> {
    // Start the downloaded version directly. The program that is running now may already have
    // been deleted or replaced, so its own path is not a safe thing to start.
    let staged = read_current(root).map(|c| updates_dir(root).join(c.file)).filter(|p| p.is_file());
    let (exe, jumped) = match staged {
        Some(p) => (p, true),
        None => match std::env::current_exe() {
            // Linux adds " (deleted)" to the path of a program whose file was removed
            Ok(e) => (PathBuf::from(e.to_string_lossy().trim_end_matches(" (deleted)")), false),
            Err(e) => return Some(e.to_string()),
        },
    };
    let mut cmd = Command::new(exe);
    cmd.args(std::env::args_os().skip(1));
    if jumped {
        cmd.env("BLITZ_JUMPED", "1");
    } else {
        cmd.env_remove("BLITZ_JUMPED");
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        let err = cmd.exec();
        Some(err.to_string())
    }
    #[cfg(not(unix))]
    {
        match cmd.spawn() {
            Ok(_) => std::process::exit(0),
            Err(e) => Some(e.to_string()),
        }
    }
}

/* ------------------------------------------------------------------ */
/* Background checking, for the window                                  */
/* ------------------------------------------------------------------ */

struct UState {
    ready: Option<String>,
    msg: String,
    busy: bool,
}

static STATE: Mutex<UState> = Mutex::new(UState { ready: None, msg: String::new(), busy: false });
static FORCE: AtomicBool = AtomicBool::new(false);

/// The version waiting for a restart, if there is one.
pub fn ready_version() -> Option<String> {
    STATE.lock().ok().and_then(|s| s.ready.clone())
}

/// One line for the settings screen about how updating is going.
pub fn status_line() -> String {
    let Ok(s) = STATE.lock() else { return String::new() };
    if let Some(v) = &s.ready {
        return format!("Version {} is installed. Restart Blitz to use it.", v);
    }
    if s.busy {
        return "Checking for updates…".to_string();
    }
    if s.msg.is_empty() && repo().is_none() {
        return "Updates are not set up in this build.".to_string();
    }
    s.msg.clone()
}

/// Ask for a check right away (the settings button).
pub fn request_check() {
    FORCE.store(true, Ordering::SeqCst);
}

fn set_state(f: impl FnOnce(&mut UState)) {
    if let Ok(mut s) = STATE.lock() {
        f(&mut s);
    }
}

/// Start the thread that looks for releases: shortly after start, then every few hours, and
/// whenever `request_check` is called. Automatic checks follow the "update automatically" setting.
pub fn start(app: Arc<App>, ctx: eframe::egui::Context) {
    std::thread::spawn(move || {
        let mut last: Option<Instant> = None;
        let mut waited = 0u64;
        loop {
            std::thread::sleep(Duration::from_secs(2));
            waited += 2;
            let forced = FORCE.swap(false, Ordering::SeqCst);
            let due = waited >= 8 && last.map_or(true, |t| t.elapsed() >= CHECK_EVERY);
            if !(forced || (due && app.settings().auto_update)) {
                continue;
            }
            last = Some(Instant::now());
            if ready_version().is_some() {
                continue;
            }
            let Some(repo) = repo() else {
                set_state(|s| s.msg = "Updates are not set up in this build.".to_string());
                ctx.request_repaint();
                continue;
            };
            set_state(|s| s.busy = true);
            ctx.request_repaint();
            let res = check_and_stage(&app.root, &repo, VERSION, &api_base(), true);
            set_state(|s| {
                s.busy = false;
                match &res {
                    Ok(Outcome::UpToDate) => s.msg = format!("Blitz {} is up to date.", VERSION),
                    Ok(Outcome::Ready(v)) => s.ready = Some(v.clone()),
                    Err(e) => s.msg = format!("Could not check for updates: {}", e),
                }
            });
            ctx.request_repaint();
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("blitz-updater-{}-{}", name, std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    /// A release archive holding a "launcher" that is a shell script printing `says`.
    fn archive(says: &str) -> Vec<u8> {
        let script = format!("#!/bin/sh\necho \"{}\"\n", says);
        let mut tar = tar::Builder::new(Vec::new());
        let mut h = tar::Header::new_gnu();
        h.set_size(script.len() as u64);
        h.set_mode(0o755);
        h.set_cksum();
        tar.append_data(&mut h, BINARY, script.as_bytes()).unwrap();
        let raw = tar.into_inner().unwrap();
        let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        gz.write_all(&raw).unwrap();
        gz.finish().unwrap()
    }

    #[test]
    fn repo_names() {
        assert_eq!(parse_repo("owner/name").as_deref(), Some("owner/name"));
        assert_eq!(parse_repo("https://github.com/owner/name").as_deref(), Some("owner/name"));
        assert_eq!(parse_repo("https://github.com/owner/name.git/").as_deref(), Some("owner/name"));
        assert_eq!(parse_repo("git@github.com:owner/name.git").as_deref(), Some("owner/name"));
        assert_eq!(parse_repo(""), None);
        assert_eq!(parse_repo("justaname"), None);
        assert_eq!(parse_repo("a/b/c"), None);
        assert_eq!(parse_repo("owner/na me"), None);
    }

    #[test]
    fn version_order() {
        assert!(newer("0.4.0", "0.3.0"));
        assert!(newer("v0.3.10", "0.3.9"));
        assert!(newer("1.0", "0.99.99"));
        assert!(!newer("v1.0", "1.0.0"));
        assert!(!newer("0.3.0", "0.3.0"));
        assert!(!newer("0.2.9", "0.3.0"));
        assert!(newer("0.4.0-rc1", "0.3.0"));
    }

    #[test]
    fn chooses_the_right_asset() {
        let json = |tag: &str, pre: bool| {
            format!(
                r#"{{"tag_name":"{}","draft":false,"prerelease":{},"assets":[
                {{"name":"blitz-launcher-linux-x86_64.tar.gz","browser_download_url":"https://x/a.tgz","digest":"sha256:{}"}},
                {{"name":"blitz-launcher-linux-x86_64.tar.gz.sha256","browser_download_url":"https://x/a.sha"}},
                {{"name":"other.zip","browser_download_url":"https://x/o.zip"}}]}}"#,
                tag,
                pre,
                "ab".repeat(32)
            )
        };
        let name = "blitz-launcher-linux-x86_64.tar.gz";
        let rel: Release = serde_json::from_str(&json("v0.4.0", false)).unwrap();
        let f = choose(&rel, name, "0.3.0").unwrap().unwrap();
        assert_eq!(f.version, "0.4.0");
        assert_eq!(f.url, "https://x/a.tgz");
        assert_eq!(f.sha256.as_deref(), Some("ab".repeat(32).as_str()));
        assert_eq!(f.sha256_url.as_deref(), Some("https://x/a.sha"));
        // not newer, or a pre-release: nothing to do
        assert_eq!(choose(&rel, name, "0.4.0").unwrap(), None);
        let pre: Release = serde_json::from_str(&json("v9.0.0", true)).unwrap();
        assert_eq!(choose(&pre, name, "0.3.0").unwrap(), None);
        // a newer release without a file for this machine is an error, a odd tag too
        assert!(choose(&rel, "blitz-launcher-linux-aarch64.tar.gz", "0.3.0").is_err());
        let odd: Release = serde_json::from_str(&json("v1/../x", false)).unwrap();
        assert!(choose(&odd, name, "0.3.0").is_err());
    }

    #[test]
    #[cfg(unix)]
    fn stages_a_working_update_and_refuses_bad_ones() {
        let root = tmp("stage");
        let good = archive("Blitz Launcher 9.9.9");
        let sum = hex::encode(Sha256::digest(&good));
        stage(&root, "9.9.9", &good, Some(&sum), true).unwrap();
        let cur = read_current(&root).unwrap();
        assert_eq!(cur.version, "9.9.9");
        assert!(updates_dir(&root).join(&cur.file).is_file());

        // wrong checksum
        assert!(stage(&root, "9.9.9", &good, Some(&"0".repeat(64)), true).is_err());
        // a program that says another version, or is missing from the archive
        assert!(stage(&root, "9.9.8", &archive("Blitz Launcher 1.0.0"), None, true).is_err());
        assert!(stage(&root, "9.9.8", b"not an archive", None, false).is_err());
        // the good one is still the current one
        assert_eq!(read_current(&root).unwrap().version, "9.9.9");

        // a newer install replaces the older file
        stage(&root, "10.0.0", &archive("Blitz Launcher 10.0.0"), None, true).unwrap();
        assert!(!updates_dir(&root).join("blitz-launcher-9.9.9").exists());
        assert_eq!(read_current(&root).unwrap().version, "10.0.0");
        let _ = fs::remove_dir_all(&root);
    }

    /// A tiny web server on a free port: answers each path with the given bytes, `n` requests in
    /// all. `routes` gets the server's address, so a page can point at other pages of the server.
    fn serve(n: usize, routes: impl FnOnce(&str) -> Vec<(String, Vec<u8>)>) -> String {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", l.local_addr().unwrap());
        let routes = routes(&base);
        std::thread::spawn(move || {
            for _ in 0..n {
                let Ok((mut s, _)) = l.accept() else { return };
                let mut buf = [0u8; 4096];
                let k = s.read(&mut buf).unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..k]).to_string();
                let path = req.split_whitespace().nth(1).unwrap_or("/").to_string();
                let hit = routes.iter().find(|(p, _)| *p == path).map(|(_, b)| b.clone());
                let (status, body) = match hit {
                    Some(b) => ("200 OK", b),
                    None => ("404 Not Found", b"no".to_vec()),
                };
                let head = format!("HTTP/1.1 {}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", status, body.len());
                let _ = s.write_all(head.as_bytes());
                let _ = s.write_all(&body);
            }
        });
        base
    }

    #[test]
    #[cfg(target_os = "linux")]
    fn finds_downloads_and_installs_a_release() {
        let root = tmp("flow");
        let name = asset_name().unwrap();
        let tgz = archive("Blitz Launcher 9.9.9");
        let sum = hex::encode(Sha256::digest(&tgz));
        let (n2, tgz2) = (name.clone(), tgz.clone());
        // requests: up to date (1), install (2: release + download), asked again (1), no repo (1)
        let base = serve(5, move |base| {
            let api = format!(
                r#"{{"tag_name":"v9.9.9","draft":false,"prerelease":false,"assets":[
                   {{"name":"{n}","browser_download_url":"{b}/dl/{n}","digest":"sha256:{s}"}}]}}"#,
                n = n2,
                b = base,
                s = sum
            );
            vec![("/repos/owner/name/releases/latest".to_string(), api.into_bytes()), (format!("/dl/{}", n2), tgz2)]
        });

        // already the newest: nothing happens
        assert_eq!(check_and_stage(&root, "owner/name", "9.9.9", &base, true).unwrap(), Outcome::UpToDate);
        assert!(read_current(&root).is_none());
        // an older program installs the newer one
        assert_eq!(check_and_stage(&root, "owner/name", "0.3.0", &base, true).unwrap(), Outcome::Ready("9.9.9".into()));
        assert_eq!(read_current(&root).unwrap().version, "9.9.9");
        // asking again does not download it again
        assert_eq!(check_and_stage(&root, "owner/name", "0.3.0", &base, true).unwrap(), Outcome::Ready("9.9.9".into()));
        // a repository without releases is an error, not a crash
        assert!(check_and_stage(&root, "owner/missing", "0.3.0", &base, true).is_err());
        let _ = fs::remove_dir_all(&root);
    }
}
