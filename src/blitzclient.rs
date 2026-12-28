//! Blitz Client: a bare launcher for your own Fabric mods.
//!
//! Pressing Play makes (once) a plain Fabric instance called "Blitz Client", brings its mods
//! folder in line with the **mods folder** (below), makes sure Fabric API is there, and starts the
//! game. Nothing else is added: no built-in mod, no settings, no extra mods.
//!
//! The mods folder is called `client-mods` and it exists in two places, both of them used:
//!
//! * **in the project's GitHub repository.** Upload, replace or delete `.jar` files there (from the
//!   browser is fine). The launcher reads the folder through GitHub's contents API, so no release
//!   and no new launcher build is needed.
//! * **in the Blitz data folder on this computer** (the "Open mods folder" button). A jar here wins
//!   over a jar with the same name on GitHub.
//!
//! The launcher keeps a note of which files it put into the game (`blitz-synced.json`). New files
//! are added, files whose content changed are replaced, and files that disappeared from the folders
//! are removed. Files it did not put there itself (Fabric API, hand-added jars) are never touched.
//! This runs on every Play and, while the launcher is open and the game is not running, every few
//! minutes, so a mod you change on GitHub reaches the game without anyone doing anything.
//!
//! An optional `minecraft-version.txt` in the folder (one line, e.g. `1.21.11`) sets the Minecraft
//! version; without it `MC` below is used.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use sha1::{Digest, Sha1};

use crate::app::{App, Instance, Run};
use crate::http;
use crate::util::{self, Error, Result};

/// Name of the instance the launcher keeps for the client.
pub const NAME: &str = "Blitz Client";
/// The Minecraft version used when the mods folder does not say otherwise.
pub const MC: &str = "1.21.11";
/// Fabric API on Modrinth; almost every Fabric mod needs it.
pub const FABRIC_API: &str = "P7dR8mSH";
/// The folder's name, both in the repository and in the Blitz data folder.
pub const MODS_FOLDER: &str = "client-mods";
/// Optional file in the folder that names the Minecraft version.
pub const VERSION_FILE: &str = "minecraft-version.txt";

/// What the launcher put into the game's mods folder, so it knows what it may replace or remove.
const MANIFEST: &str = "blitz-synced.json";
/// Left over from the earlier client with a built-in mod and optimization mods; removed if found.
const LEGACY_JAR: &str = "blitz-client.jar";
const LEGACY_PROJECTS: [&str; 9] = [
    "JYQhtZtO", "AANobbMI", "gvQqBUqZ", "uXXizFIs", "nmDcB62a", "NNAgCjsB", "51shyZVL", "fQEb0iXm", "VSNURh3q",
];
/// The biggest jar that is accepted.
const MAX_JAR: u64 = 128 << 20;

/// Dismisses the prompts a first start would otherwise wait on.
const FIRST_RUN_OPTIONS: &str = "onboardAccessibility:false\nskipMultiplayerWarning:true\ntutorialStep:none\njoinedFirstServer:true\n";

static LAUNCHING: AtomicBool = AtomicBool::new(false);
static LAST: Mutex<Option<SyncInfo>> = Mutex::new(None);

/// True while a launch is being set up (so the Play button can wait).
pub fn launching() -> bool {
    LAUNCHING.load(Ordering::SeqCst)
}

pub fn is_client_instance(i: &Instance) -> bool {
    i.name == NAME && i.loader == "fabric"
}

/// `--play-client` makes Blitz start in client mode and press Play by itself once signed in.
pub fn wants_auto_play<I: IntoIterator<Item = String>>(args: I) -> bool {
    args.into_iter().any(|a| a == "--play-client")
}

/// The mods folder on this computer.
pub fn local_dir(root: &Path) -> PathBuf {
    root.join(MODS_FOLDER)
}

/// The mods folder's page on GitHub, if this build knows its repository.
pub fn github_folder_url() -> Option<String> {
    crate::updater::repo().map(|r| format!("https://github.com/{}/tree/HEAD/{}", r, MODS_FOLDER))
}

/* ------------------------------------------------------------------ */
/* What the last check found (shown on the client page)                */
/* ------------------------------------------------------------------ */

#[derive(Clone, Debug)]
pub struct SyncInfo {
    pub at: Instant,
    /// The mods that are in the folders right now.
    pub names: Vec<String>,
    pub note: String,
    /// The note is a problem rather than good news.
    pub warn: bool,
}

pub fn last_sync() -> Option<SyncInfo> {
    LAST.lock().unwrap().clone()
}

fn record(names: Vec<String>, note: String, warn: bool) {
    *LAST.lock().unwrap() = Some(SyncInfo { at: Instant::now(), names, note, warn });
}

/// What one synchronisation did.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SyncReport {
    pub added: Vec<String>,
    pub updated: Vec<String>,
    pub removed: Vec<String>,
    pub failed: Vec<String>,
    /// Why GitHub could not be read (the mods that are already installed were kept).
    pub offline: Option<String>,
    /// Every mod that is meant to be in the game.
    pub names: Vec<String>,
}

impl SyncReport {
    pub fn note(&self) -> (String, bool) {
        if let Some(f) = self.failed.first() {
            return (format!("Could not update {}", f), true);
        }
        let mut parts = Vec::new();
        if !self.added.is_empty() {
            parts.push(format!("{} added", self.added.len()));
        }
        if !self.updated.is_empty() {
            parts.push(format!("{} updated", self.updated.len()));
        }
        if !self.removed.is_empty() {
            parts.push(format!("{} removed", self.removed.len()));
        }
        if self.offline.is_some() {
            let head = "Could not reach GitHub, so the mods already installed were kept.";
            return (if parts.is_empty() { head.to_string() } else { format!("{} ({})", head, parts.join(", ")) }, true);
        }
        if parts.is_empty() {
            ("Up to date.".to_string(), false)
        } else {
            (format!("Updated: {}.", parts.join(", ")), false)
        }
    }
}

/* ------------------------------------------------------------------ */
/* The folders                                                         */
/* ------------------------------------------------------------------ */

/// One file in the GitHub folder.
#[derive(Clone, Debug, PartialEq)]
pub struct Remote {
    pub name: String,
    /// Git's id for the file's content; it changes whenever the file does.
    pub sha: String,
    pub url: String,
}

#[derive(Clone, Debug, PartialEq)]
enum Source {
    Local(PathBuf),
    Remote(String),
}

/// A mod that should be in the game.
#[derive(Clone, Debug, PartialEq)]
struct Want {
    name: String,
    sha: String,
    source: Source,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
struct Synced {
    sha: String,
    remote: bool,
}

type SyncedMap = BTreeMap<String, Synced>;

/// Git's id for a file's bytes (`git hash-object`). GitHub lists files with it, so comparing it
/// tells whether a file changed without downloading it.
fn git_sha(bytes: &[u8]) -> String {
    let mut h = Sha1::new();
    h.update(format!("blob {}\0", bytes.len()).as_bytes());
    h.update(bytes);
    hex::encode(h.finalize())
}

/// A jar is a zip file.
fn looks_like_jar(b: &[u8]) -> bool {
    b.len() >= 64 && b.starts_with(b"PK")
}

fn listing_url() -> Option<String> {
    let repo = crate::updater::repo()?;
    Some(format!("{}/repos/{}/contents/{}", crate::updater::api_base(), repo, MODS_FOLDER))
}

fn parse_listing(body: &[u8]) -> Result<Vec<Remote>> {
    let v: serde_json::Value = serde_json::from_slice(body).map_err(|_| Error::new("GitHub's file list could not be read."))?;
    let arr = v.as_array().ok_or_else(|| Error::new("GitHub did not answer with a folder."))?;
    let mut out = Vec::new();
    for f in arr {
        let s = |k: &str| f.get(k).and_then(|x| x.as_str()).unwrap_or("").to_string();
        if s("type") != "file" {
            continue;
        }
        let r = Remote { name: s("name"), sha: s("sha"), url: s("download_url") };
        if !r.name.is_empty() && !r.sha.is_empty() && !r.url.is_empty() {
            out.push(r);
        }
    }
    Ok(out)
}

/// The files in the repository's mods folder. A folder that does not exist yet is simply empty.
fn fetch_remote_from(url: &str) -> Result<Vec<Remote>> {
    let r = http::get_any(url, &[("Accept", "application/vnd.github+json")])?;
    match r.status {
        200 => parse_listing(&r.body),
        404 => Ok(Vec::new()),
        403 | 429 => Err(Error::new("GitHub is limiting requests right now")),
        s => Err(Error::new(format!("GitHub answered HTTP {}", s))),
    }
}

fn fetch_remote() -> Result<Vec<Remote>> {
    match listing_url() {
        Some(u) => fetch_remote_from(&u),
        None => Ok(Vec::new()),
    }
}

/// The jars in the folder on this computer.
fn read_local(dir: &Path) -> Vec<Want> {
    let mut out = Vec::new();
    let Ok(rd) = fs::read_dir(dir) else { return out };
    for e in rd.flatten() {
        let name = e.file_name().to_string_lossy().to_string();
        let path = e.path();
        if !util::valid_mod_file(&name) || !path.is_file() {
            continue;
        }
        if e.metadata().map(|m| m.len() > MAX_JAR).unwrap_or(true) {
            continue;
        }
        if let Ok(b) = fs::read(&path) {
            if looks_like_jar(&b) {
                out.push(Want { name, sha: git_sha(&b), source: Source::Local(path) });
            }
        }
    }
    out
}

/// Both folders as one list. A jar on this computer wins over one on GitHub with the same name.
fn merge(remote: &[Remote], local: Vec<Want>) -> Vec<Want> {
    let mut by: BTreeMap<String, Want> = BTreeMap::new();
    for r in remote {
        if util::valid_mod_file(&r.name) {
            by.insert(r.name.clone(), Want { name: r.name.clone(), sha: r.sha.clone(), source: Source::Remote(r.url.clone()) });
        }
    }
    for l in local {
        by.insert(l.name.clone(), l);
    }
    // a Blitz Loader jar in the folder is the game's loader, never a mod
    by.into_values().filter(|w| !is_loader_file(&w.name)).collect()
}

/* ------------------------------------------------------------------ */
/* The Blitz Loader                                                    */
/* ------------------------------------------------------------------ */

/// `blitz-loader-0.20.1.jar` in the client-mods folder (GitHub or this computer) is a build of the
/// Blitz Loader (Fabric Loader plus Blitz) for Fabric Loader 0.20.1. The Blitz Client runs on it
/// instead of stock Fabric Loader.
pub const LOADER_PREFIX: &str = "blitz-loader-";

/// `blitz-loader-0.20.1.jar` is the loader of Fabric Loader 0.20.1.
pub fn loader_version_of(name: &str) -> Option<String> {
    let v = name.strip_prefix(LOADER_PREFIX)?.strip_suffix(".jar")?;
    let ok = !v.is_empty()
        && v.len() <= 32
        && v.chars().next().map_or(false, |c| c.is_ascii_digit())
        && v.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '+' | '-' | '_'));
    ok.then(|| v.to_string())
}

fn is_loader_file(name: &str) -> bool {
    name.starts_with(LOADER_PREFIX)
}

/// Compare dotted version numbers: 0.20.1 is newer than 0.9.3.
fn cmp_versions(a: &str, b: &str) -> std::cmp::Ordering {
    let nums = |s: &str| -> Vec<u64> { s.split(|c: char| !c.is_ascii_digit()).filter(|p| !p.is_empty()).map(|p| p.parse().unwrap_or(0)).collect() };
    nums(a).cmp(&nums(b))
}

/// The loader jar to use: from both folders (the one on this computer wins over GitHub's with the
/// same name); when there are several, the newest version.
fn loader_want(remote: &[Remote], local: Vec<Want>) -> Option<Want> {
    let mut by: BTreeMap<String, Want> = BTreeMap::new();
    for r in remote {
        if loader_version_of(&r.name).is_some() {
            by.insert(r.name.clone(), Want { name: r.name.clone(), sha: r.sha.clone(), source: Source::Remote(r.url.clone()) });
        }
    }
    for l in local {
        if loader_version_of(&l.name).is_some() {
            by.insert(l.name.clone(), l);
        }
    }
    by.into_values().max_by(|a, b| cmp_versions(&loader_version_of(&a.name).unwrap_or_default(), &loader_version_of(&b.name).unwrap_or_default()))
}

/// Only a real Blitz Loader is used: a Fabric Loader jar that has the Blitz classes in it.
fn valid_loader_jar(bytes: &[u8]) -> bool {
    let Ok(mut z) = zip::ZipArchive::new(std::io::Cursor::new(bytes)) else { return false };
    z.by_name("net/fabricmc/loader/impl/launch/knot/KnotClient.class").is_ok() && z.by_name("net/fabricmc/loader/impl/BlitzHotLoader.class").is_ok()
}

/// The loader the client runs on (saved by `sync_blitz_loader`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BlitzLoader {
    pub file: String,
    /// The Fabric Loader version it is built from.
    pub version: String,
    /// Git's id of the jar (what GitHub lists), to tell when it changed.
    pub sha: String,
}

struct Plan {
    write: Vec<Want>,
    remove: Vec<String>,
}

/// What has to change: files that are new, changed or missing are written; files that this launcher
/// installed earlier and that are no longer wanted are removed. When GitHub could not be read
/// (`remote_ok` is false) the mods that came from it are left alone rather than assumed gone.
fn plan(want: &[Want], have: &SyncedMap, remote_ok: bool, present: &dyn Fn(&str) -> bool) -> Plan {
    let mut write = Vec::new();
    for w in want {
        let same = have.get(&w.name).map(|h| h.sha == w.sha).unwrap_or(false);
        if !same || !present(&w.name) {
            write.push(w.clone());
        }
    }
    let remove = have
        .iter()
        .filter(|(n, h)| (remote_ok || !h.remote) && !want.iter().any(|w| &w.name == *n))
        .map(|(n, _)| n.clone())
        .collect();
    Plan { write, remove }
}

fn fetch_bytes(w: &Want) -> Result<Vec<u8>> {
    let b = match &w.source {
        Source::Local(p) => fs::read(p)?,
        Source::Remote(u) => http::get_limited(u, MAX_JAR)?,
    };
    if !looks_like_jar(&b) {
        return Err(Error::new("is not a valid jar file"));
    }
    if git_sha(&b) != w.sha {
        return Err(Error::new("did not match its checksum (it may have changed while it was being copied)"));
    }
    Ok(b)
}

fn write_atomic(dir: &Path, name: &str, bytes: &[u8]) -> Result<()> {
    let tmp = dir.join(format!("{}.part", name));
    if let Err(e) = fs::write(&tmp, bytes) {
        let _ = fs::remove_file(&tmp);
        return Err(e.into());
    }
    if let Err(e) = fs::rename(&tmp, dir.join(name)) {
        let _ = fs::remove_file(&tmp);
        return Err(e.into());
    }
    Ok(())
}

/* ------------------------------------------------------------------ */
/* Minecraft version                                                   */
/* ------------------------------------------------------------------ */

/// The version named in a `minecraft-version.txt`: the first non-empty line, if it looks like one.
pub fn parse_version(text: &str) -> Option<String> {
    let line = text.trim_start_matches('\u{feff}').lines().map(str::trim).find(|l| !l.is_empty())?;
    let ok = line.len() <= 24 && line.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'));
    ok.then(|| line.to_string())
}

fn local_version(root: &Path) -> Option<String> {
    fs::read_to_string(local_dir(root).join(VERSION_FILE)).ok().and_then(|t| parse_version(&t))
}

fn remote_version(remote: &[Remote]) -> Option<String> {
    let r = remote.iter().find(|r| r.name == VERSION_FILE)?;
    let b = http::get_limited(&r.url, 4096).ok()?;
    parse_version(&String::from_utf8_lossy(&b))
}

/// The version to play: this computer's file, then GitHub's, then what the instance already is
/// (so being offline never moves it), then the built-in default.
pub fn pick_mc(local: Option<String>, remote: Option<String>, existing: Option<&str>) -> String {
    local.or(remote).or_else(|| existing.map(String::from)).unwrap_or_else(|| MC.to_string())
}

/* ------------------------------------------------------------------ */
/* The instance                                                        */
/* ------------------------------------------------------------------ */

impl App {
    pub fn client_instance(&self) -> Option<Instance> {
        self.list_instances().into_iter().find(is_client_instance)
    }

    /// The mods folder on this computer, created if it is not there yet.
    pub fn client_mods_dir(&self) -> PathBuf {
        let d = local_dir(&self.root);
        let _ = fs::create_dir_all(&d);
        d
    }

    fn manifest_path(&self, id: &str) -> PathBuf {
        self.inst_dir(id).join(MANIFEST)
    }

    fn load_synced(&self, id: &str) -> SyncedMap {
        fs::read(self.manifest_path(id)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
    }

    fn save_synced(&self, id: &str, m: &SyncedMap) {
        if let Ok(b) = serde_json::to_vec_pretty(m) {
            let _ = fs::write(self.manifest_path(id), b);
        }
    }

    /// Bring the instance's mods in line with the two folders. Never fatal: whatever cannot be
    /// done is listed in the report and the game starts with what is there.
    fn sync_mods(&self, id: &str, remote: &Result<Vec<Remote>>) -> SyncReport {
        let dir = self.mods_dir(id);
        let _ = fs::create_dir_all(&dir);
        let empty: &[Remote] = &[];
        let (listed, remote_ok, offline) = match remote {
            Ok(l) => (l.as_slice(), true, None),
            Err(e) => (empty, false, Some(e.to_string())),
        };
        let want = merge(listed, read_local(&local_dir(&self.root)));
        let mut have = self.load_synced(id);
        let todo = plan(&want, &have, remote_ok, &|n| dir.join(n).is_file());
        let mut rep = SyncReport { offline, names: want.iter().map(|w| w.name.trim_end_matches(".jar").to_string()).collect(), ..Default::default() };
        {
            let _g = self.mod_lock.lock().unwrap();
            for n in &todo.remove {
                match fs::remove_file(dir.join(n)) {
                    Ok(()) => rep.removed.push(n.clone()),
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                    Err(e) => {
                        rep.failed.push(format!("{}: {}", n, e));
                        continue;
                    }
                }
                have.remove(n);
            }
            for w in &todo.write {
                let existed = have.contains_key(&w.name) || dir.join(&w.name).is_file();
                match fetch_bytes(w).and_then(|b| write_atomic(&dir, &w.name, &b)) {
                    Ok(()) => {
                        have.insert(w.name.clone(), Synced { sha: w.sha.clone(), remote: matches!(w.source, Source::Remote(_)) });
                        if existed { rep.updated.push(w.name.clone()) } else { rep.added.push(w.name.clone()) }
                    }
                    Err(e) => rep.failed.push(format!("{}: {}", w.name, e)),
                }
            }
        }
        self.save_synced(id, &have);
        rep
    }

    fn loader_dir(&self) -> PathBuf {
        self.root.join("blitz-loader")
    }

    /// The Blitz Loader saved by `sync_blitz_loader`, if its jar is still there.
    pub fn blitz_loader(&self) -> Option<(PathBuf, BlitzLoader)> {
        let b = fs::read(self.loader_dir().join("active.json")).ok()?;
        let l: BlitzLoader = serde_json::from_slice(&b).ok()?;
        loader_version_of(&l.file)?;
        let p = self.loader_dir().join(&l.file);
        p.is_file().then_some((p, l))
    }

    /// Look for a Blitz Loader jar (GitHub's client-mods folder and the one on this computer) and keep a
    /// checked copy. Anything wrong with it falls back to the copy already kept, and without one to stock Fabric.
    pub fn sync_blitz_loader(&self, remote: &Result<Vec<Remote>>, run: &Run) -> Option<BlitzLoader> {
        let empty: &[Remote] = &[];
        let (listed, remote_ok) = match remote {
            Ok(l) => (l.as_slice(), true),
            Err(_) => (empty, false),
        };
        let current = self.blitz_loader();
        let keep = |c: &Option<(PathBuf, BlitzLoader)>| c.as_ref().map(|x| x.1.clone());
        let Some(w) = loader_want(listed, read_local(&local_dir(&self.root))) else {
            if remote_ok {
                // taken out of the folders: back to stock Fabric Loader
                let _ = fs::remove_dir_all(self.loader_dir());
                return None;
            }
            return keep(&current);
        };
        if let Some((_, l)) = &current {
            if l.file == w.name && l.sha == w.sha {
                return Some(l.clone());
            }
        }
        let version = loader_version_of(&w.name)?;
        let dir = self.loader_dir();
        let saved = fetch_bytes(&w).and_then(|b| {
            if !valid_loader_jar(&b) {
                return Err(Error::new("is not a Blitz Loader (a Fabric Loader jar with the Blitz classes in it)"));
            }
            fs::create_dir_all(&dir)?;
            write_atomic(&dir, &w.name, &b)
        });
        match saved {
            Ok(()) => {
                let l = BlitzLoader { file: w.name.clone(), version, sha: w.sha.clone() };
                let json = serde_json::to_vec_pretty(&l).unwrap_or_default();
                if write_atomic(&dir, "active.json", &json).is_err() {
                    return keep(&current);
                }
                if let Ok(rd) = fs::read_dir(&dir) {
                    for e in rd.flatten() {
                        let n = e.file_name().to_string_lossy().to_string();
                        if n.ends_with(".jar") && n != w.name {
                            let _ = fs::remove_file(e.path());
                        }
                    }
                }
                run.log_line(&format!("[launcher] Blitz Loader {} updated", l.version));
                Some(l)
            }
            Err(e) => {
                run.log_line(&format!("[launcher] could not use {}: {}", w.name, e));
                keep(&current)
            }
        }
    }

    /// Make the Fabric profile of the Blitz Client use the Blitz Loader jar in place of stock Fabric Loader.
    /// Only when the jar is built from the very Fabric Loader version the profile was made for (its libraries
    /// match that version); otherwise the game starts on stock Fabric and the console says why.
    pub fn apply_blitz_loader(&self, vj: &mut crate::launch::VersionJson, inst: &Instance, run: &Run) {
        use crate::launch::{Download, LibDownloads, Library};
        let Some((jar, l)) = self.blitz_loader() else {
            run.log_line("[launcher] Fabric Loader: stock (no Blitz Loader in the client-mods folder)");
            return;
        };
        if l.version != inst.loader_version {
            run.log_line(&format!("[launcher] Fabric Loader: stock (the Blitz Loader is for {}, this game uses {})", l.version, inst.loader_version));
            return;
        }
        let Some(idx) = vj.libraries.iter().position(|x| x.name.starts_with("net.fabricmc:fabric-loader:")) else {
            run.log_line("[launcher] Fabric Loader: stock (the profile has no fabric-loader library)");
            return;
        };
        let res = (|| -> Result<(String, Download)> {
            let bytes = fs::read(&jar)?;
            let mut h = Sha1::new();
            h.update(&bytes);
            let sha1 = hex::encode(h.finalize());
            let name = format!("net.fabricmc:fabric-loader:{}-blitz", l.version);
            let path = crate::launch::maven_path(&name);
            let dest = util::safe_join(&self.shared.join("libraries"), &path)?;
            if !util::file_ok(&dest, bytes.len() as i64, &sha1) {
                if let Some(p) = dest.parent() {
                    fs::create_dir_all(p)?;
                }
                let tmp = dest.with_extension("jar.part");
                fs::write(&tmp, &bytes)?;
                fs::rename(&tmp, &dest)?;
            }
            Ok((name, Download { sha1, size: bytes.len() as i64, url: String::new(), path }))
        })();
        match res {
            Ok((name, d)) => {
                vj.libraries[idx] = Library { name, downloads: Some(LibDownloads { artifact: Some(d), classifiers: None }), ..Default::default() };
                run.log_line(&format!("[launcher] Fabric Loader: Blitz Loader {}", l.version));
            }
            Err(e) => run.log_line(&format!("[launcher] Fabric Loader: stock (could not set up the Blitz Loader: {})", e)),
        }
    }

    /// The periodic check while the launcher is open: update the mods if that is safe right now,
    /// and in any case remember what the folders hold, for the client page.
    pub fn client_check(&self) {
        if launching() {
            return;
        }
        let remote = fetch_remote();
        let inst = self.client_instance();
        let idle = inst.as_ref().map(|i| self.run_for(&i.id).status().state == "idle").unwrap_or(false);
        if let (Some(i), true) = (&inst, idle) {
            let rep = self.sync_mods(&i.id, &remote);
            let (note, warn) = rep.note();
            record(rep.names, note, warn);
            return;
        }
        let empty: &[Remote] = &[];
        let listed: &[Remote] = remote.as_ref().map(|l| l.as_slice()).unwrap_or(empty);
        let names: Vec<String> = merge(listed, read_local(&local_dir(&self.root))).iter().map(|w| w.name.trim_end_matches(".jar").to_string()).collect();
        let (note, warn) = match (&inst, &remote) {
            (_, Err(_)) => ("Could not reach GitHub.".to_string(), true),
            (None, _) => ("These are installed the first time you press Play.".to_string(), false),
            (Some(_), _) => ("The game is busy; changes are applied once it is closed.".to_string(), false),
        };
        record(names, note, warn);
    }

    /// Take out what the earlier client (with its own mod and optimization mods) left behind.
    fn clean_legacy(&self, id: &str) {
        let _ = fs::remove_file(self.mods_dir(id).join(LEGACY_JAR));
        let _ = fs::remove_file(self.inst_dir(id).join("blitz-client.version"));
        let _ = fs::remove_file(self.inst_dir(id).join("blitz-optimization.json"));
        for e in self.list_mods(id).unwrap_or_default() {
            if e.managed && LEGACY_PROJECTS.contains(&e.project_id.as_str()) {
                let _ = self.remove_mod(id, &e.file);
            }
        }
    }

    /// An instance made for another Minecraft version is moved to `mc` in place (worlds and
    /// settings are kept; the mods are removed and installed again for the new version).
    fn migrate_client_instance(&self, inst: Instance, mc: &str) -> Result<Instance> {
        if inst.mc == mc {
            return Ok(inst);
        }
        let m = self.manifest().map_err(|e| Error::new(format!("Could not reach Mojang's servers: {}", e)))?;
        let kind = m
            .versions
            .iter()
            .find(|e| e.id == mc)
            .map(|e| e.kind.clone())
            .ok_or_else(|| Error::new(format!("Minecraft {} is not a version Mojang lists.", mc)))?;
        let vers = self.loader_versions("fabric", mc)?;
        let v = vers
            .iter()
            .find(|v| v.recommended)
            .or_else(|| vers.iter().find(|v| v.stable))
            .or_else(|| vers.first())
            .ok_or_else(|| Error::new(format!("Fabric does not have a loader for Minecraft {} yet.", mc)))?;
        let dir = self.mods_dir(&inst.id);
        for n in self.load_synced(&inst.id).keys() {
            let _ = fs::remove_file(dir.join(n));
        }
        let _ = fs::remove_file(self.manifest_path(&inst.id));
        for e in self.list_mods(&inst.id).unwrap_or_default() {
            if e.project_id == FABRIC_API || e.file.to_lowercase().starts_with("fabric-api") {
                let _ = self.remove_mod(&inst.id, &e.file);
            }
        }
        let mut inst = inst;
        inst.mc = mc.to_string();
        inst.mc_type = kind;
        inst.loader_version = v.id.clone();
        self.save_instance(&inst)?;
        Ok(inst)
    }

    /// Fabric API, unless it is already there (from Modrinth or from the mods folder).
    fn ensure_fabric_api(&self, id: &str, run: &Run) -> Result<()> {
        let has = self
            .list_mods(id)
            .map(|m| m.iter().any(|e| e.project_id == FABRIC_API || e.file.to_lowercase().starts_with("fabric-api") || e.title.to_lowercase() == "fabric api"))
            .unwrap_or(false);
        if has {
            return Ok(());
        }
        run.set_phase("Installing Fabric API", 0);
        self.install_mod(id, FABRIC_API)
            .map(|_| ())
            .map_err(|e| Error::new(format!("Fabric API could not be installed ({}). Check your connection and press Play again.", e)))
    }

    /// Minecraft's first start shows screens that wait for a click (accessibility onboarding, the
    /// multiplayer warning, tutorial hints). Starting from an options file that already has them
    /// dismissed means nobody has to touch the game. An existing options file is never changed.
    fn seed_options(&self, id: &str) {
        let path = self.game_dir(id).join("options.txt");
        if path.exists() {
            return;
        }
        if let Some(dir) = path.parent() {
            let _ = fs::create_dir_all(dir);
        }
        let _ = fs::write(&path, FIRST_RUN_OPTIONS);
    }

    fn wait_idle(&self, id: &str) -> Result<()> {
        let run = self.run_for(id);
        let t0 = Instant::now();
        loop {
            let st = run.status();
            if st.state == "idle" {
                return if st.err.is_empty() { Ok(()) } else { Err(Error::new(st.err)) };
            }
            if t0.elapsed() > Duration::from_secs(45 * 60) {
                return Err(Error::new("Setting up Blitz Client took too long."));
            }
            std::thread::sleep(Duration::from_millis(400));
        }
    }

    /// Set everything up and start the game. Runs on a background thread (the GUI calls it through
    /// `Handle::act`); progress shows on the instance's status, and any error is returned.
    pub fn launch_client(self: &std::sync::Arc<Self>) -> Result<()> {
        if !self.signed_in() {
            return Err(crate::auth::sign_in_required());
        }
        if LAUNCHING.swap(true, Ordering::SeqCst) {
            return Err(Error::new("Blitz Client is already being set up."));
        }
        struct Reset;
        impl Drop for Reset {
            fn drop(&mut self) {
                LAUNCHING.store(false, Ordering::SeqCst);
            }
        }
        let _reset = Reset;

        // what the folders hold now (GitHub being unreachable is not fatal)
        let remote = fetch_remote();
        let existing = self.client_instance();
        let mc = pick_mc(
            local_version(&self.root),
            remote.as_ref().ok().and_then(|l| remote_version(l)),
            existing.as_ref().map(|i| i.mc.as_str()),
        );

        let inst = match existing {
            Some(i) => {
                if self.run_for(&i.id).status().state != "idle" {
                    return Err(Error::new("Blitz Client is already starting or running."));
                }
                i
            }
            None => {
                let vers = self.loader_versions("fabric", &mc)?;
                let v = vers
                    .iter()
                    .find(|v| v.recommended)
                    .or_else(|| vers.iter().find(|v| v.stable))
                    .or_else(|| vers.first())
                    .ok_or_else(|| Error::new(format!("Fabric does not have a loader for Minecraft {} yet.", mc)))?;
                // its own memory setting (no limit to start with), not the Launcher's default
                self.create_instance(NAME, &mc, "fabric", &v.id, 0)?
            }
        };
        let run = self.run_for(&inst.id);
        // creating the instance starts its download in the background; wait for that to finish
        self.wait_idle(&inst.id)?;
        let inst = self.migrate_client_instance(inst, &mc)?;
        {
            let mut r = run.inner.lock().unwrap();
            r.state = "installing".into();
            r.phase = "Updating mods".into();
            r.err = String::new();
            r.done = 0;
            r.total = 0;
        }
        run.log_line("[launcher] Updating mods");
        self.clean_legacy(&inst.id);
        let rep = self.sync_mods(&inst.id, &remote);
        for (what, list) in [("added", &rep.added), ("updated", &rep.updated), ("removed", &rep.removed)] {
            if !list.is_empty() {
                run.log_line(&format!("[launcher] mods {}: {}", what, list.join(", ")));
            }
        }
        for f in &rep.failed {
            run.log_line(&format!("[launcher] could not update {}", f));
        }
        if let Some(e) = &rep.offline {
            run.log_line(&format!("[launcher] could not read the mods folder on GitHub ({}); using the mods already installed", e));
        }
        let (note, warn) = rep.note();
        record(rep.names.clone(), note, warn);

        // the Blitz Loader (if there is one) becomes the client's Fabric Loader. It is built for one
        // Fabric Loader version, so the instance moves to that version when Fabric offers it
        let inst = match self.sync_blitz_loader(&remote, &run) {
            Some(l) if inst.loader_version != l.version => {
                let offered = self.loader_versions("fabric", &inst.mc).map(|v| v.iter().any(|x| x.id == l.version)).unwrap_or(false);
                if offered {
                    let mut i = inst.clone();
                    i.loader_version = l.version.clone();
                    self.save_instance(&i)?;
                    run.log_line(&format!("[launcher] Fabric Loader set to {} for the Blitz Loader", l.version));
                    i
                } else {
                    run.log_line(&format!("[launcher] Fabric has no loader {} for Minecraft {}", l.version, inst.mc));
                    inst
                }
            }
            _ => inst,
        };

        // Fabric refuses to start (with an error window that waits for a click) when a mod's
        // dependency is missing, so a failure here stops the launch with a clear message
        if let Err(e) = self.ensure_fabric_api(&inst.id, &run) {
            run.fail(&e);
            return Err(e);
        }
        self.seed_options(&inst.id);
        {
            let mut r = run.inner.lock().unwrap();
            r.state = "idle".into();
            r.phase = String::new();
        }
        self.start_job(&inst.id, true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;

    fn temp_root(tag: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!("blitz-test-{}-{}-{}", tag, std::process::id(), crate::app::now_ms()));
        let _ = fs::remove_dir_all(&p);
        fs::create_dir_all(&p).unwrap();
        p
    }

    fn jar(seed: u8) -> Vec<u8> {
        let mut b = b"PK\x03\x04".to_vec();
        b.extend((0..2000u32).map(|i| ((i as u8).wrapping_add(seed)) % 251));
        b
    }

    fn want_local(name: &str, bytes: &[u8]) -> Want {
        Want { name: name.into(), sha: git_sha(bytes), source: Source::Local(PathBuf::from(name)) }
    }

    /// A tiny local web server: path -> body. Serves `n` requests then stops.
    fn serve(routes: Vec<(&'static str, Vec<u8>)>, n: usize) -> String {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = l.local_addr().unwrap();
        std::thread::spawn(move || {
            for _ in 0..n {
                let Ok((mut s, _)) = l.accept() else { return };
                let mut buf = [0u8; 2048];
                let k = s.read(&mut buf).unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..k]).to_string();
                let path = req.split_whitespace().nth(1).unwrap_or("/").to_string();
                let body = routes.iter().find(|(p, _)| *p == path).map(|(_, b)| b.clone());
                let head = if body.is_some() { "200 OK" } else { "404 Not Found" };
                let body = body.unwrap_or_default();
                let _ = write!(s, "HTTP/1.1 {}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", head, body.len());
                let _ = s.write_all(&body);
            }
        });
        format!("http://{}", addr)
    }

    fn app_with_client(root: &PathBuf) -> std::sync::Arc<App> {
        let app = App::new(root.clone());
        app.save_instance(&Instance { id: "blitz-client".into(), name: NAME.into(), mc: MC.into(), loader: "fabric".into(), ..Default::default() }).unwrap();
        app
    }

    #[test]
    fn git_sha_matches_git() {
        // `printf 'hello\n' | git hash-object --stdin`
        assert_eq!(git_sha(b"hello\n"), "ce013625030ba8dba906f756967f9e9ca394464a");
        // the empty file
        assert_eq!(git_sha(b""), "e69de29bb2d1d6434b8b29ae775ad8c2e48c5391");
    }

    #[test]
    fn reads_github_folder_listings() {
        let body = serde_json::json!([
            {"name": "armor-hud.jar", "type": "file", "sha": "aa11", "download_url": "https://raw.githubusercontent.com/o/r/main/client-mods/armor-hud.jar"},
            {"name": "sub", "type": "dir", "sha": "bb22", "download_url": null},
            {"name": "README.md", "type": "file", "sha": "cc33", "download_url": "https://raw.githubusercontent.com/o/r/main/client-mods/README.md"}
        ]);
        let l = parse_listing(body.to_string().as_bytes()).unwrap();
        assert_eq!(l.len(), 2);
        assert_eq!(l[0], Remote { name: "armor-hud.jar".into(), sha: "aa11".into(), url: "https://raw.githubusercontent.com/o/r/main/client-mods/armor-hud.jar".into() });
        // a single file or an error object is not a folder
        assert!(parse_listing(b"{\"message\":\"Not Found\"}").is_err());
        assert!(parse_listing(b"garbage").is_err());
    }

    #[test]
    fn a_missing_folder_is_empty_and_errors_are_errors() {
        let base = serve(vec![], 1);
        assert_eq!(fetch_remote_from(&format!("{}/contents/client-mods", base)).unwrap(), Vec::new());
        assert!(fetch_remote_from("http://127.0.0.1:1/nothing").is_err());
    }

    #[test]
    fn local_jars_win_and_non_jars_are_ignored() {
        let remote = vec![
            Remote { name: "a.jar".into(), sha: "1".into(), url: "u1".into() },
            Remote { name: "b.jar".into(), sha: "2".into(), url: "u2".into() },
            Remote { name: "README.md".into(), sha: "3".into(), url: "u3".into() },
            Remote { name: "../evil.jar".into(), sha: "4".into(), url: "u4".into() },
        ];
        let m = merge(&remote, vec![want_local("b.jar", &jar(1)), want_local("c.jar", &jar(2))]);
        let names: Vec<_> = m.iter().map(|w| w.name.as_str()).collect();
        assert_eq!(names, ["a.jar", "b.jar", "c.jar"]);
        assert!(matches!(m[0].source, Source::Remote(_)));
        assert!(matches!(m[1].source, Source::Local(_)), "this computer's copy wins");
    }

    fn fake_loader_jar(with_blitz: bool) -> Vec<u8> {
        use std::io::Write;
        let mut z = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        let o = zip::write::SimpleFileOptions::default();
        z.start_file("net/fabricmc/loader/impl/launch/knot/KnotClient.class", o).unwrap();
        z.write_all(&[0xCA; 80]).unwrap();
        if with_blitz {
            z.start_file("net/fabricmc/loader/impl/BlitzHotLoader.class", o).unwrap();
            z.write_all(&[0xFE; 80]).unwrap();
        }
        z.finish().unwrap().into_inner()
    }

    #[test]
    fn loader_jars_are_named_by_the_fabric_loader_version_they_are_built_from() {
        assert_eq!(loader_version_of("blitz-loader-0.20.1.jar").as_deref(), Some("0.20.1"));
        assert_eq!(loader_version_of("blitz-loader-0.20.1+blitz.2.jar").as_deref(), Some("0.20.1+blitz.2"));
        for bad in ["blitz-loader.jar", "blitz-loader-.jar", "blitz-loader-x.jar", "blitz-loader-0.20.1.zip", "sodium.jar", "blitz-loader-0/../1.jar"] {
            assert!(loader_version_of(bad).is_none(), "{}", bad);
        }
        assert_eq!(cmp_versions("0.20.1", "0.9.3"), std::cmp::Ordering::Greater);
        assert_eq!(cmp_versions("0.18.1", "0.18.1"), std::cmp::Ordering::Equal);
    }

    #[test]
    fn a_loader_jar_is_never_treated_as_a_mod_and_the_newest_local_one_wins() {
        let r = |n: &str, sha: &str| Remote { name: n.into(), sha: sha.into(), url: format!("https://x/{}", n) };
        let remote = vec![r("sodium.jar", "a"), r("blitz-loader-0.18.1.jar", "b"), r("blitz-loader-0.20.1.jar", "c")];
        let local = vec![Want { name: "blitz-loader-0.19.0.jar".into(), sha: "d".into(), source: Source::Local(PathBuf::from("/x")) }];
        let mods = merge(&remote, local.clone());
        assert_eq!(mods.iter().map(|w| w.name.as_str()).collect::<Vec<_>>(), vec!["sodium.jar"]);
        assert_eq!(loader_want(&remote, local).unwrap().name, "blitz-loader-0.20.1.jar");
        // the same name on this computer beats GitHub's
        let mine = Want { name: "blitz-loader-0.20.1.jar".into(), sha: "mine".into(), source: Source::Local(PathBuf::from("/x")) };
        assert_eq!(loader_want(&remote, vec![mine]).unwrap().sha, "mine");
        assert!(loader_want(&[], vec![]).is_none());
        assert!(valid_loader_jar(&fake_loader_jar(true)));
        assert!(!valid_loader_jar(&fake_loader_jar(false)), "stock Fabric Loader is not a Blitz Loader");
        assert!(!valid_loader_jar(b"not a zip at all, just text"));
    }

    #[test]
    fn the_client_runs_on_the_blitz_loader_when_there_is_one() {
        use crate::launch::{Library, VersionJson};
        let root = std::env::temp_dir().join(format!("blitz-loader-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let app = App::new(root.clone());
        let inst = Instance { id: "c1".into(), name: NAME.into(), mc: "1.21.11".into(), loader: "fabric".into(), loader_version: "0.20.1".into(), ..Default::default() };
        let run = app.run_for("c1");
        let profile = || VersionJson {
            libraries: vec![
                Library { name: "org.ow2.asm:asm:9.9".into(), ..Default::default() },
                Library { name: "net.fabricmc:fabric-loader:0.20.1".into(), url: "https://maven.fabricmc.net/".into(), ..Default::default() },
            ],
            ..Default::default()
        };

        // nothing saved: stock Fabric, profile untouched
        let mut vj = profile();
        app.apply_blitz_loader(&mut vj, &inst, &run);
        assert_eq!(vj.libraries[1].name, "net.fabricmc:fabric-loader:0.20.1");

        // a jar on this computer is picked up (GitHub being unreachable does not matter)
        let jar = fake_loader_jar(true);
        let folder = local_dir(&root);
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join("blitz-loader-0.20.1.jar"), &jar).unwrap();
        let offline: Result<Vec<Remote>> = Err(Error::new("offline"));
        let l = app.sync_blitz_loader(&offline, &run).expect("the loader is found");
        assert_eq!((l.version.as_str(), l.file.as_str()), ("0.20.1", "blitz-loader-0.20.1.jar"));
        // and kept while offline with the file gone from view
        assert!(app.blitz_loader().is_some());

        let mut vj = profile();
        app.apply_blitz_loader(&mut vj, &inst, &run);
        assert_eq!(vj.libraries.len(), 2);
        assert_eq!(vj.libraries[0].name, "org.ow2.asm:asm:9.9", "the other libraries are untouched");
        assert_eq!(vj.libraries[1].name, "net.fabricmc:fabric-loader:0.20.1-blitz");
        let d = vj.libraries[1].downloads.as_ref().unwrap().artifact.as_ref().unwrap();
        let on_disk = fs::read(app.shared.join("libraries").join(&d.path)).unwrap();
        assert_eq!(on_disk, jar, "the library file is the Blitz Loader");
        assert_eq!(d.size, jar.len() as i64);

        // built for another Fabric Loader than the game uses: stock, with the reason in the log
        let other = Instance { loader_version: "0.19.0".into(), ..inst.clone() };
        let mut vj = profile();
        app.apply_blitz_loader(&mut vj, &other, &run);
        assert_eq!(vj.libraries[1].name, "net.fabricmc:fabric-loader:0.20.1");

        // a file that is not a Blitz Loader is refused and the saved one stays
        fs::write(folder.join("blitz-loader-0.21.0.jar"), fake_loader_jar(false)).unwrap();
        let l2 = app.sync_blitz_loader(&offline, &run).unwrap();
        assert_eq!(l2.version, "0.20.1");
        let _ = fs::remove_file(folder.join("blitz-loader-0.21.0.jar"));

        // taken off GitHub and off this computer while GitHub is reachable: back to stock Fabric
        let _ = fs::remove_file(folder.join("blitz-loader-0.20.1.jar"));
        assert!(app.sync_blitz_loader(&Ok(Vec::new()), &run).is_none());
        assert!(app.blitz_loader().is_none());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn plan_adds_replaces_removes_and_keeps_github_mods_when_offline() {
        let (a, b2) = (jar(1), jar(2));
        let want = vec![want_local("a.jar", &a), want_local("b.jar", &b2)];
        let mut have = SyncedMap::new();
        have.insert("a.jar".into(), Synced { sha: git_sha(&a), remote: true });
        have.insert("b.jar".into(), Synced { sha: "old".into(), remote: true });
        have.insert("gone.jar".into(), Synced { sha: "x".into(), remote: true });
        have.insert("mine.jar".into(), Synced { sha: "y".into(), remote: false });
        let there = |_: &str| true;
        let p = plan(&want, &have, true, &there);
        assert_eq!(p.write.iter().map(|w| w.name.as_str()).collect::<Vec<_>>(), ["b.jar"], "only the changed one");
        assert_eq!(p.remove, ["gone.jar", "mine.jar"]);
        // GitHub unreachable: what came from it stays
        let p = plan(&want, &have, false, &there);
        assert_eq!(p.remove, ["mine.jar"]);
        // a deleted file comes back
        let p = plan(&want, &have, true, &|n| n != "a.jar");
        assert!(p.write.iter().any(|w| w.name == "a.jar"));
    }

    #[test]
    fn version_file_rules() {
        assert_eq!(parse_version("1.21.11\n").as_deref(), Some("1.21.11"));
        assert_eq!(parse_version("\u{feff}\n  26.1.2  \nignored").as_deref(), Some("26.1.2"));
        assert_eq!(parse_version("1.21; rm -rf /"), None);
        assert_eq!(parse_version("   \n"), None);
        assert_eq!(pick_mc(Some("1.20.1".into()), Some("1.21".into()), Some("1.19")), "1.20.1");
        assert_eq!(pick_mc(None, Some("1.21".into()), Some("1.19")), "1.21");
        assert_eq!(pick_mc(None, None, Some("1.19")), "1.19", "offline keeps the instance where it is");
        assert_eq!(pick_mc(None, None, None), MC);
    }

    /// The whole feature without the network: GitHub is a local server, the game folder is real.
    #[test]
    fn sync_installs_updates_and_removes_mods() {
        let root = temp_root("sync");
        let app = app_with_client(&root);
        let (armor, armor2, potion, mine) = (jar(1), jar(2), jar(3), jar(4));
        let base = serve(vec![("/armor.jar", armor.clone()), ("/potion.jar", potion.clone()), ("/armor2.jar", armor2.clone())], 3);
        let listed = |files: Vec<(&str, &Vec<u8>, &str)>| -> Result<Vec<Remote>> {
            Ok(files.into_iter().map(|(n, b, p)| Remote { name: n.into(), sha: git_sha(b), url: format!("{}{}", base, p) }).collect())
        };
        let mods = app.mods_dir("blitz-client");
        // a file the launcher did not put there must survive everything
        fs::create_dir_all(&mods).unwrap();
        fs::write(mods.join("fabric-api-1.jar"), jar(9)).unwrap();
        // and one on this computer
        fs::create_dir_all(local_dir(&root)).unwrap();
        fs::write(local_dir(&root).join("mine.jar"), &mine).unwrap();

        let rep = app.sync_mods("blitz-client", &listed(vec![("armor.jar", &armor, "/armor.jar"), ("potion.jar", &potion, "/potion.jar")]));
        assert!(rep.failed.is_empty(), "{:?}", rep.failed);
        assert_eq!(rep.added, ["armor.jar", "mine.jar", "potion.jar"]);
        assert_eq!(fs::read(mods.join("armor.jar")).unwrap(), armor);
        assert_eq!(fs::read(mods.join("mine.jar")).unwrap(), mine);
        assert!(!mods.join("armor.jar.part").exists());

        // nothing changed: nothing happens (and nothing is downloaded: the server is out of requests for these)
        let same = listed(vec![("armor.jar", &armor, "/armor.jar"), ("potion.jar", &potion, "/potion.jar")]);
        let rep = app.sync_mods("blitz-client", &same);
        assert!(rep.added.is_empty() && rep.updated.is_empty() && rep.removed.is_empty() && rep.failed.is_empty(), "{:?}", rep);
        assert_eq!(rep.note(), ("Up to date.".to_string(), false));

        // the armor mod is changed on GitHub and the potion mod deleted there
        let rep = app.sync_mods("blitz-client", &listed(vec![("armor.jar", &armor2, "/armor2.jar")]));
        assert_eq!(rep.updated, ["armor.jar"]);
        assert_eq!(rep.removed, ["potion.jar"]);
        assert_eq!(fs::read(mods.join("armor.jar")).unwrap(), armor2);
        assert!(!mods.join("potion.jar").exists());
        assert!(mods.join("fabric-api-1.jar").exists(), "foreign files are never touched");

        // GitHub down: everything stays, and the report says so
        let rep = app.sync_mods("blitz-client", &Err(Error::new("no network")));
        assert!(rep.removed.is_empty());
        assert!(mods.join("armor.jar").exists() && mods.join("mine.jar").exists());
        assert!(rep.note().1);

        // a jar removed from this computer's folder leaves the game too
        fs::remove_file(local_dir(&root).join("mine.jar")).unwrap();
        let rep = app.sync_mods("blitz-client", &Err(Error::new("no network")));
        assert_eq!(rep.removed, ["mine.jar"]);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn a_download_that_does_not_match_its_checksum_is_refused() {
        let root = temp_root("badsum");
        let app = app_with_client(&root);
        let real = jar(1);
        let base = serve(vec![("/x.jar", jar(7))], 1);
        let remote = Ok(vec![Remote { name: "x.jar".into(), sha: git_sha(&real), url: format!("{}/x.jar", base) }]);
        let rep = app.sync_mods("blitz-client", &remote);
        assert_eq!(rep.failed.len(), 1, "{:?}", rep);
        assert!(!app.mods_dir("blitz-client").join("x.jar").exists());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn leftovers_of_the_old_client_are_removed() {
        let root = temp_root("legacy");
        let app = app_with_client(&root);
        let mods = app.mods_dir("blitz-client");
        fs::create_dir_all(&mods).unwrap();
        fs::write(mods.join(LEGACY_JAR), b"PK").unwrap();
        fs::write(mods.join("lithium.jar"), b"PK").unwrap();
        fs::write(mods.join("other.jar"), b"PK").unwrap();
        fs::write(
            app.inst_dir("blitz-client").join("mods.json"),
            serde_json::json!({"gvQqBUqZ": {"projectId": "gvQqBUqZ", "title": "Lithium", "file": "lithium.jar", "managed": true}}).to_string(),
        )
        .unwrap();
        app.clean_legacy("blitz-client");
        assert!(!mods.join(LEGACY_JAR).exists() && !mods.join("lithium.jar").exists());
        assert!(mods.join("other.jar").exists());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn an_instance_already_on_the_right_version_is_not_touched() {
        let root = temp_root("mig");
        let app = App::new(root.clone());
        let inst = Instance { id: "blitz-client".into(), name: NAME.into(), mc: MC.into(), loader: "fabric".into(), loader_version: "0.20.1".into(), ..Default::default() };
        app.save_instance(&inst).unwrap();
        let same = app.migrate_client_instance(inst.clone(), MC).unwrap();
        assert_eq!((same.mc.as_str(), same.loader_version.as_str()), (MC, "0.20.1"));
        let _ = fs::remove_dir_all(&root);
    }

    /// The point of hiding it: the launcher's instance list must never contain Blitz Client,
    /// while client mode can still reach it.
    #[test]
    fn the_client_instance_is_not_in_the_launchers_instance_list() {
        let root = temp_root("hide");
        let app = App::new(root.clone());
        app.save_instance(&Instance { id: "my-world".into(), name: "My World".into(), mc: "1.21.1".into(), loader: "vanilla".into(), ..Default::default() }).unwrap();
        app.save_instance(&Instance { id: "blitz-client".into(), name: NAME.into(), mc: MC.into(), loader: "fabric".into(), ..Default::default() }).unwrap();
        // a vanilla instance that merely has the same name is a normal instance and stays visible
        app.save_instance(&Instance { id: "lookalike".into(), name: NAME.into(), mc: "1.21.1".into(), loader: "vanilla".into(), ..Default::default() }).unwrap();

        let h = crate::gui::state::Handle::new(app.clone(), eframe::egui::Context::default());
        h.refresh();
        let snap = h.snapshot();
        let listed: Vec<String> = snap.instances.iter().map(|v| v.inst.id.clone()).collect();
        assert!(listed.contains(&"my-world".to_string()));
        assert!(listed.contains(&"lookalike".to_string()));
        assert!(!listed.contains(&"blitz-client".to_string()), "client must be hidden: {listed:?}");
        assert_eq!(snap.client.as_ref().map(|v| v.inst.id.as_str()), Some("blitz-client"));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn first_run_options_skip_the_prompts_and_never_overwrite_the_players_own() {
        let root = temp_root("opts");
        let app = app_with_client(&root);
        let path = app.game_dir("blitz-client").join("options.txt");
        app.seed_options("blitz-client");
        let text = fs::read_to_string(&path).unwrap();
        for line in ["onboardAccessibility:false", "skipMultiplayerWarning:true", "tutorialStep:none", "joinedFirstServer:true"] {
            assert!(text.lines().any(|l| l == line), "missing {line}");
        }
        fs::write(&path, "fov:0.5\nonboardAccessibility:true\n").unwrap();
        app.seed_options("blitz-client");
        assert_eq!(fs::read_to_string(&path).unwrap(), "fov:0.5\nonboardAccessibility:true\n");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn the_hands_free_flag_is_recognised() {
        let a = |v: &[&str]| wants_auto_play(v.iter().map(|s| s.to_string()));
        assert!(a(&["blitz-launcher", "--play-client"]));
        assert!(a(&["blitz-launcher", "--other", "--play-client"]));
        assert!(!a(&["blitz-launcher"]));
        assert!(!a(&["blitz-launcher", "--version"]));
    }
}
