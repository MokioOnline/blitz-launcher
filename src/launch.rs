//! Version metadata, libraries, assets and starting the game.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::{Deserialize, Deserializer};

use crate::app::{now_ms, App, Instance, Run, RESOURCES_URL};
use crate::auth::{self, Account};
use crate::http;
use crate::util::{self, Error, Result};

/* ------------------------------------------------------------------ */
/* Version JSON                                                        */
/* ------------------------------------------------------------------ */

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Download {
    pub sha1: String,
    pub size: i64,
    pub url: String,
    pub path: String,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct RuleOs {
    pub name: String,
    pub arch: String,
    pub version: String,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Rule {
    pub action: String,
    pub os: Option<RuleOs>,
    pub features: Option<HashMap<String, bool>>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct LibDownloads {
    pub artifact: Option<Download>,
    pub classifiers: Option<HashMap<String, Download>>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Extract {
    pub exclude: Vec<String>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Library {
    pub name: String,
    pub url: String,
    pub downloads: Option<LibDownloads>,
    pub rules: Vec<Rule>,
    pub natives: Option<HashMap<String, String>>,
    pub extract: Option<Extract>,
}

#[derive(Clone, Debug, Default)]
pub struct ArgEntry {
    pub rules: Vec<Rule>,
    pub value: Vec<String>,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum StrOrVec {
    One(String),
    Many(Vec<String>),
}

#[derive(Deserialize)]
#[serde(untagged)]
enum RawArg {
    Plain(String),
    Full {
        #[serde(default)]
        rules: Vec<Rule>,
        value: StrOrVec,
    },
}

impl<'de> Deserialize<'de> for ArgEntry {
    fn deserialize<D: Deserializer<'de>>(d: D) -> std::result::Result<Self, D::Error> {
        let raw = RawArg::deserialize(d)?;
        Ok(match raw {
            RawArg::Plain(s) => ArgEntry { rules: Vec::new(), value: vec![s] },
            RawArg::Full { rules, value } => ArgEntry {
                rules,
                value: match value {
                    StrOrVec::One(s) => vec![s],
                    StrOrVec::Many(v) => v,
                },
            },
        })
    }
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Arguments {
    pub game: Vec<ArgEntry>,
    pub jvm: Vec<ArgEntry>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct AssetIndexRef {
    pub id: String,
    pub url: String,
    pub sha1: String,
    pub size: i64,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct VersionDownloads {
    pub client: Option<Download>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct JavaVersion {
    #[serde(rename = "majorVersion")]
    pub major_version: i64,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct LogFile {
    pub id: String,
    pub sha1: String,
    pub size: i64,
    pub url: String,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct LogClient {
    pub argument: String,
    pub file: LogFile,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Logging {
    pub client: Option<LogClient>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct VersionJson {
    pub id: String,
    #[serde(rename = "inheritsFrom")]
    pub inherits_from: String,
    #[serde(rename = "type")]
    pub kind: String,
    #[serde(rename = "mainClass")]
    pub main_class: String,
    #[serde(rename = "minecraftArguments")]
    pub minecraft_arguments: String,
    pub arguments: Option<Arguments>,
    pub libraries: Vec<Library>,
    #[serde(rename = "assetIndex")]
    pub asset_index: AssetIndexRef,
    pub downloads: VersionDownloads,
    #[serde(rename = "javaVersion")]
    pub java_version: JavaVersion,
    pub logging: Option<Logging>,
}

pub fn read_version(p: &Path) -> Result<VersionJson> {
    let b = fs::read(p)?;
    serde_json::from_slice(&b).map_err(|e| Error::new(format!("bad version file {}: {}", p.display(), e)))
}

/// Apply a loader profile (child) on top of the vanilla version (parent).
pub fn merge_versions(parent: &VersionJson, child: &VersionJson) -> VersionJson {
    let mut m = parent.clone();
    if !child.id.is_empty() {
        m.id = child.id.clone();
    }
    if !child.main_class.is_empty() {
        m.main_class = child.main_class.clone();
    }
    if !child.minecraft_arguments.is_empty() {
        // old Forge profiles replace the whole argument string
        m.minecraft_arguments = child.minecraft_arguments.clone();
    }
    let mut libs = child.libraries.clone();
    libs.extend(parent.libraries.iter().cloned());
    m.libraries = libs;
    if parent.arguments.is_some() || child.arguments.is_some() {
        let mut args = Arguments::default();
        for src in [&parent.arguments, &child.arguments] {
            if let Some(s) = src {
                args.jvm.extend(s.jvm.iter().cloned());
                args.game.extend(s.game.iter().cloned());
            }
        }
        m.arguments = Some(args);
    }
    m
}

/* ------------------------------------------------------------------ */
/* Rules and libraries                                                 */
/* ------------------------------------------------------------------ */

pub fn os_name() -> &'static str {
    match std::env::consts::OS {
        "windows" => "windows",
        "macos" => "osx",
        _ => "linux",
    }
}

fn arch_match(s: &str) -> bool {
    let arch = std::env::consts::ARCH;
    match s {
        "x86" => arch == "x86",
        "x86_64" | "amd64" => arch == "x86_64",
        "arm64" | "aarch64" => arch == "aarch64",
        _ => true,
    }
}

pub fn arch_bits() -> &'static str {
    if std::env::consts::ARCH == "x86" {
        "32"
    } else {
        "64"
    }
}

fn rule_matches(r: &Rule) -> bool {
    if let Some(os) = &r.os {
        if !os.name.is_empty() && os.name != os_name() {
            return false;
        }
        if !os.arch.is_empty() && !arch_match(&os.arch) {
            return false;
        }
    }
    if let Some(f) = &r.features {
        // no optional feature (demo mode, custom resolution...) is enabled
        if f.values().any(|want| *want) {
            return false;
        }
    }
    true
}

pub fn rules_allow(rules: &[Rule]) -> bool {
    if rules.is_empty() {
        return true;
    }
    let mut allowed = false;
    for r in rules {
        if rule_matches(r) {
            allowed = r.action == "allow";
        }
    }
    allowed
}

/// Split a Maven name `group:artifact:version[:classifier][@ext]`.
pub fn maven_parts(name: &str) -> (String, String, String, String, String) {
    let mut ext = "jar".to_string();
    let mut base = name;
    if let Some(i) = name.rfind('@') {
        ext = name[i + 1..].to_string();
        base = &name[..i];
    }
    let p: Vec<&str> = base.split(':').collect();
    let get = |i: usize| p.get(i).map(|s| s.to_string()).unwrap_or_default();
    (get(0), get(1), get(2), get(3), ext)
}

fn lib_key(name: &str) -> String {
    let (g, a, _, c, _) = maven_parts(name);
    if c.is_empty() {
        format!("{}:{}", g, a)
    } else {
        format!("{}:{}:{}", g, a, c)
    }
}

pub fn maven_path(name: &str) -> String {
    let (g, a, v, c, ext) = maven_parts(name);
    let mut file = format!("{}-{}", a, v);
    if !c.is_empty() {
        file.push('-');
        file.push_str(&c);
    }
    format!("{}/{}/{}/{}.{}", g.replace('.', "/"), a, v, file, ext)
}

#[derive(Clone, Debug)]
pub struct Dl {
    pub url: String,
    pub dest: PathBuf,
    pub size: i64,
    pub sha1: String,
}

#[derive(Clone, Debug)]
pub struct NativeJar {
    pub path: PathBuf,
    pub exclude: Vec<String>,
}

pub fn parallel<T, F>(items: Vec<T>, workers: usize, f: F) -> Result<()>
where
    T: Send,
    F: Fn(T) -> Result<()> + Sync,
{
    let queue = Mutex::new(items.into_iter());
    let failed = AtomicBool::new(false);
    let first: Mutex<Option<Error>> = Mutex::new(None);
    std::thread::scope(|s| {
        for _ in 0..workers.max(1) {
            s.spawn(|| loop {
                if failed.load(Ordering::SeqCst) {
                    break;
                }
                let item = { queue.lock().unwrap().next() };
                match item {
                    None => break,
                    Some(it) => {
                        if let Err(e) = f(it) {
                            failed.store(true, Ordering::SeqCst);
                            let mut g = first.lock().unwrap();
                            if g.is_none() {
                                *g = Some(e);
                            }
                        }
                    }
                }
            });
        }
    });
    let res = first.into_inner().unwrap();
    match res {
        Some(e) => Err(e),
        None => Ok(()),
    }
}

/* ------------------------------------------------------------------ */
/* Preparing an instance                                               */
/* ------------------------------------------------------------------ */

pub struct Plan {
    pub acct: Option<Account>,
    pub vj: VersionJson,
    pub version_id: String,
    pub classpath: Vec<String>,
    pub natives: Vec<NativeJar>,
    pub assets_dir: String,
    pub game_assets: String,
    pub log_cfg: String,
    pub java: String,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct AssetObj {
    hash: String,
    size: i64,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct AssetIndexFile {
    objects: HashMap<String, AssetObj>,
    r#virtual: bool,
    map_to_resources: bool,
}

impl App {
    pub fn library_jobs(&self, vj: &VersionJson) -> (Vec<String>, Vec<NativeJar>, Vec<Dl>) {
        let libs = self.shared.join("libraries");
        let mut seen: HashSet<String> = HashSet::new();
        let mut cp: Vec<String> = Vec::new();
        let mut natives: Vec<NativeJar> = Vec::new();
        let mut jobs: Vec<Dl> = Vec::new();

        let add = |d: &Download, jobs: &mut Vec<Dl>| -> PathBuf {
            let dest = util::safe_join(&libs, &d.path).unwrap_or_else(|_| libs.join("invalid"));
            jobs.push(Dl { url: d.url.clone(), dest: dest.clone(), size: d.size, sha1: d.sha1.clone() });
            dest
        };

        for lib in &vj.libraries {
            if !rules_allow(&lib.rules) {
                continue;
            }
            let key = lib_key(&lib.name);
            if !seen.insert(key) {
                continue;
            }
            if let Some(nat) = &lib.natives {
                let cls = nat.get(os_name()).cloned().unwrap_or_default().replace("${arch}", arch_bits());
                if !cls.is_empty() {
                    if let Some(dls) = &lib.downloads {
                        if let Some(cl) = &dls.classifiers {
                            if let Some(d) = cl.get(&cls) {
                                let ex = lib.extract.as_ref().map(|e| e.exclude.clone()).unwrap_or_default();
                                let p = add(d, &mut jobs);
                                natives.push(NativeJar { path: p, exclude: ex });
                            }
                        }
                    }
                }
                if let Some(dls) = &lib.downloads {
                    if let Some(a) = &dls.artifact {
                        let p = add(a, &mut jobs);
                        cp.push(p.to_string_lossy().to_string());
                    }
                }
                continue;
            }
            if let Some(dls) = &lib.downloads {
                if let Some(a) = &dls.artifact {
                    let p = add(a, &mut jobs);
                    cp.push(p.to_string_lossy().to_string());
                }
                continue;
            }
            // Maven-style entry (Fabric / Quilt): no downloads block, just a name and a repository URL.
            let rel = maven_path(&lib.name);
            let mut base = if lib.url.is_empty() { "https://libraries.minecraft.net/".to_string() } else { lib.url.clone() };
            if !base.ends_with('/') {
                base.push('/');
            }
            let d = Download { url: format!("{}{}", base, rel), path: rel, ..Default::default() };
            let p = add(&d, &mut jobs);
            cp.push(p.to_string_lossy().to_string());
        }
        (cp, natives, jobs)
    }

    pub fn run_downloads(&self, run: &Run, phase: &str, jobs: Vec<Dl>, workers: usize) -> Result<()> {
        run.set_phase(phase, jobs.len());
        parallel(jobs, workers, |j: Dl| {
            if j.url.is_empty() {
                if !j.dest.exists() {
                    let n = j.dest.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
                    return Err(Error::new(format!("file is missing and has no download URL: {}", n)));
                }
            } else {
                http::fetch(&j.url, &j.dest, j.size, &j.sha1)?;
            }
            run.tick();
            Ok(())
        })
    }

    pub fn prepare(&self, inst: &Instance, run: &Run) -> Result<Plan> {
        run.set_phase("Fetching version info", 0);
        let m = self
            .manifest()
            .map_err(|e| Error::new(format!("could not reach Mojang's servers: {}", e)))?;
        let entry = m
            .versions
            .iter()
            .find(|v| v.id == inst.mc)
            .ok_or_else(|| Error::new(format!("Minecraft {} is not in Mojang's version list", inst.mc)))?
            .clone();
        let vdir = self.shared.join("versions").join(&inst.mc);
        let vj_path = vdir.join(format!("{}.json", inst.mc));
        http::fetch(&entry.url, &vj_path, 0, &entry.sha1)?;
        let mut vj = read_version(&vj_path)?;
        let mut version_id = inst.mc.clone();

        let client = vj
            .downloads
            .client
            .clone()
            .ok_or_else(|| Error::new("this version has no client download"))?;
        let mut major = vj.java_version.major_version;
        if major == 0 {
            major = 8;
        }
        let java = self.resolve_java(major as u32, run, !crate::blitzclient::is_client_instance(inst))?;
        let jar = vdir.join(format!("{}.jar", inst.mc));
        run.set_phase("Downloading Minecraft", 0);
        http::fetch(&client.url, &jar, client.size, &client.sha1)?;

        if crate::forge::uses_installer(&inst.loader) {
            // Forge / NeoForge: run their installer, then read the profile it wrote
            let id = self.install_installer_loader(&inst.loader, &inst.mc, &inst.loader_version, &java, run)?;
            let p = self.shared.join("versions").join(&id).join(format!("{}.json", id));
            let child = read_version(&p)?;
            vj = merge_versions(&vj, &child);
            vj.id = id.clone();
            version_id = id;
        } else if let Some(base) = self.loader_base(&inst.loader) {
            let id = format!("{}-loader-{}-{}", inst.loader, inst.loader_version, inst.mc);
            let p = self.shared.join("versions").join(&id).join(format!("{}.json", id));
            let u = format!(
                "{}/versions/loader/{}/{}/profile/json",
                base,
                util::url_encode(&inst.mc),
                util::url_encode(&inst.loader_version)
            );
            http::fetch(&u, &p, 0, "")
                .map_err(|e| Error::new(format!("could not download the {} profile: {}", inst.loader, e)))?;
            let child = read_version(&p)?;
            vj = merge_versions(&vj, &child);
            vj.id = id.clone();
            version_id = id;
            if inst.loader == "fabric" && crate::blitzclient::is_client_instance(inst) {
                self.apply_blitz_loader(&mut vj, inst, run);
            }
        } else if inst.loader != "vanilla" && !inst.loader.is_empty() {
            return Err(Error::new(format!(
                "the \"{}\" loader is not supported any more. Create a new instance with another loader.",
                inst.loader
            )));
        }

        let (mut cp, natives, jobs) = self.library_jobs(&vj);
        self.run_downloads(run, "Downloading libraries", jobs, 8)?;
        cp.push(jar.to_string_lossy().to_string());

        // assets
        let assets_root = self.shared.join("assets");
        let idx_path = assets_root.join("indexes").join(format!("{}.json", vj.asset_index.id));
        run.set_phase("Fetching asset index", 0);
        if !util::valid_token(&vj.asset_index.id.replace(['.', '-', '_'], "")) {
            return Err(Error::new("bad asset index name"));
        }
        http::fetch(&vj.asset_index.url, &idx_path, vj.asset_index.size, &vj.asset_index.sha1)?;
        let b = fs::read(&idx_path)?;
        let idx: AssetIndexFile =
            serde_json::from_slice(&b).map_err(|e| Error::new(format!("bad asset index: {}", e)))?;
        let mut ajobs: Vec<Dl> = Vec::new();
        let mut seen: HashSet<String> = HashSet::new();
        for o in idx.objects.values() {
            if o.hash.len() < 2 || !o.hash.chars().all(|c| c.is_ascii_hexdigit()) || !seen.insert(o.hash.clone()) {
                continue;
            }
            let pre = &o.hash[..2];
            ajobs.push(Dl {
                url: format!("{}/{}/{}", RESOURCES_URL, pre, o.hash),
                dest: assets_root.join("objects").join(pre).join(&o.hash),
                size: o.size,
                sha1: o.hash.clone(),
            });
        }
        self.run_downloads(run, "Downloading assets", ajobs, 24)?;
        let mut assets_dir = assets_root.to_string_lossy().to_string();
        let mut game_assets = assets_dir.clone();
        if idx.r#virtual || idx.map_to_resources {
            let target = if idx.map_to_resources {
                self.game_dir(&inst.id).join("resources")
            } else {
                assets_root.join("virtual").join("legacy")
            };
            for (name, o) in &idx.objects {
                if o.hash.len() < 2 {
                    continue;
                }
                let dst = util::safe_join(&target, name)?;
                if dst.exists() {
                    continue;
                }
                let src = assets_root.join("objects").join(&o.hash[..2]).join(&o.hash);
                util::copy_file(&src, &dst)?;
            }
            game_assets = target.to_string_lossy().to_string();
            if idx.r#virtual {
                assets_dir = game_assets.clone();
            }
        }

        let mut log_cfg = String::new();
        if let Some(lg) = &vj.logging {
            if let Some(c) = &lg.client {
                if !c.file.url.is_empty() {
                    let p = assets_root.join("log_configs").join(&c.file.id);
                    http::fetch(&c.file.url, &p, c.file.size, &c.file.sha1)?;
                    log_cfg = p.to_string_lossy().to_string();
                }
            }
        }
        self.mark_installed(inst);
        Ok(Plan {
            acct: None,
            vj,
            version_id,
            classpath: cp,
            natives,
            assets_dir,
            game_assets,
            log_cfg,
            java,
        })
    }

    /* ---------- installed marker ---------- */

    /// What an installation is for: this operating system and processor, and the game and loader.
    /// A different value (another computer, or the version was changed) means "install again".
    fn install_stamp(inst: &Instance) -> String {
        format!(
            "{}|{}|{}|{}|{}",
            std::env::consts::OS,
            std::env::consts::ARCH,
            inst.mc,
            inst.loader,
            inst.loader_version
        )
    }

    /// Whether the game files of this instance were installed here. Rust-client instances are
    /// built on first launch instead, so they are never held back.
    pub fn is_installed(&self, inst: &Instance) -> bool {
        if crate::rustclient::is_rust_client(&inst.loader) {
            return true;
        }
        if crate::bedrock::is_bedrock(&inst.loader) {
            return crate::bedrock::installed();
        }
        fs::read_to_string(self.inst_dir(&inst.id).join("installed.txt")).map(|s| s.trim() == Self::install_stamp(inst)).unwrap_or(false)
    }

    fn mark_installed(&self, inst: &Instance) {
        let _ = fs::write(self.inst_dir(&inst.id).join("installed.txt"), Self::install_stamp(inst));
    }

    /* ---------- launching ---------- */

    pub fn build_args(&self, inst: &Instance, plan: &Plan, natives: &str) -> Vec<String> {
        let vj = &plan.vj;
        let gd = self.game_dir(&inst.id).to_string_lossy().to_string();
        let acct = plan.acct.clone().unwrap_or_else(|| Account {
            name: "Player".into(),
            uuid: "00000000000000000000000000000000".into(),
            mc_token: "0".into(),
            ..Default::default()
        });
        let sep = if cfg!(windows) { ";" } else { ":" };
        let classpath = plan.classpath.join(sep);
        let mut vars: HashMap<&str, String> = HashMap::new();
        vars.insert("auth_player_name", acct.name.clone());
        vars.insert("version_name", plan.version_id.clone());
        vars.insert("game_directory", gd);
        vars.insert("assets_root", plan.assets_dir.clone());
        vars.insert("assets_index_name", vj.asset_index.id.clone());
        vars.insert("auth_uuid", acct.uuid.clone());
        vars.insert("auth_access_token", acct.mc_token.clone());
        vars.insert("auth_session", acct.mc_token.clone());
        vars.insert("clientid", "0".into());
        vars.insert("auth_xuid", "0".into());
        vars.insert("user_type", "msa".into());
        vars.insert("version_type", vj.kind.clone());
        vars.insert("user_properties", "{}".into());
        vars.insert("natives_directory", natives.to_string());
        vars.insert("launcher_name", "Blitz".into());
        vars.insert("launcher_version", "0.3".into());
        vars.insert("classpath", classpath.clone());
        vars.insert("classpath_separator", sep.to_string());
        vars.insert("game_assets", plan.game_assets.clone());
        vars.insert("library_directory", self.shared.join("libraries").to_string_lossy().to_string());
        vars.insert("path", plan.log_cfg.clone());
        vars.insert("profile_name", inst.name.clone());

        // 0 means no limit: no -Xmx, and Java may grow into all of the computer's memory as it needs
        let mem = util::clamp_memory(inst.memory_mb);
        let mut jvm: Vec<String> = if mem == 0 {
            vec!["-XX:MaxRAMPercentage=100".to_string()]
        } else {
            vec![format!("-Xmx{}M", mem), format!("-Xms{}M", mem.min(512))]
        };
        if cfg!(target_os = "macos") {
            jvm.push("-XstartOnFirstThread".into());
            // the dock shows this instance's logo and name instead of Java's
            if let Some(p) = crate::windowicon::icon_file(self, inst) {
                jvm.push(format!("-Xdock:icon={}", p.display()));
            }
            jvm.push(format!("-Xdock:name={}", inst.name));
        }
        let legacy = !vj.minecraft_arguments.is_empty();
        if legacy {
            jvm.push(format!("-Djava.library.path={}", natives));
            jvm.push("-Dminecraft.launcher.brand=Blitz".into());
            jvm.push("-Dminecraft.launcher.version=0.3".into());
            jvm.push("-cp".into());
            jvm.push(classpath.clone());
        }
        if let Some(a) = &vj.arguments {
            jvm.extend(expand_args(&a.jvm, &vars));
        }
        let has_cp = jvm.iter().any(|j| j == "-cp" || j == "-classpath");
        if !has_cp {
            jvm.push(format!("-Djava.library.path={}", natives));
            jvm.push("-cp".into());
            jvm.push(classpath.clone());
        }
        if let Some(lg) = &vj.logging {
            if let Some(c) = &lg.client {
                if !plan.log_cfg.is_empty() && !c.argument.is_empty() {
                    jvm.push(subst(&c.argument, &vars));
                }
            }
        }
        let mut game: Vec<String> = Vec::new();
        if legacy {
            for f in vj.minecraft_arguments.split_whitespace() {
                game.push(subst(f, &vars));
            }
        }
        if let Some(a) = &vj.arguments {
            game.extend(expand_args(&a.game, &vars));
        }
        let set = self.settings();
        // the Blitz Client has settings of its own: the Launcher's window size and Java options never reach it
        let launcher_wide = !crate::blitzclient::is_client_instance(inst);
        let (mut w, mut h, mut full) = (inst.width, inst.height, inst.fullscreen);
        if launcher_wide && w == 0 && h == 0 && !full {
            // the instance has no window preference: use the launcher-wide one
            w = set.width;
            h = set.height;
            full = set.fullscreen;
        }
        if full {
            game.push("--fullscreen".into());
        } else if w >= 320 && h >= 240 {
            game.push("--width".into());
            game.push(w.to_string());
            game.push("--height".into());
            game.push(h.to_string());
        }
        // extra Java options: launcher-wide first, then the instance's own (the last one wins)
        let extra: Vec<String> = format!("{} {}", if launcher_wide { set.jvm_args.as_str() } else { "" }, inst.jvm_args)
            .split_whitespace()
            .map(|s| s.to_string())
            .collect();
        if !extra.is_empty() {
            let mut merged: Vec<String> = jvm[..2].to_vec();
            merged.extend(extra);
            merged.extend(jvm[2..].iter().cloned());
            jvm = merged;
        }
        let mut out = jvm;
        out.push(vj.main_class.clone());
        out.extend(game);
        out
    }

    fn start(&self, inst: &Instance, plan: &Plan, run: &Arc<Run>) -> Result<()> {
        // 1) is the game really installed? Every file the game loads has to be on disk.
        let marker = self.inst_dir(&inst.id).join("installed.txt");
        let missing: Vec<&String> = plan.classpath.iter().filter(|p| !Path::new(p.as_str()).exists()).collect();
        let java_is_path = plan.java.contains('/') || plan.java.contains('\\');
        if !missing.is_empty() || (java_is_path && !Path::new(&plan.java).exists()) {
            let _ = fs::remove_file(&marker);
            let first = missing.first().map(|s| s.as_str()).unwrap_or(plan.java.as_str());
            return Err(Error::new(format!(
                "The game is not fully installed on this computer ({} file(s) missing, for example {}). Press Install to download it again",
                missing.len().max(1),
                first
            )));
        }
        // 2) is there a signed-in account the game can use?
        match &plan.acct {
            Some(a) => {
                let mins = ((a.mc_expires - crate::auth::unix_now()) / 60).max(0);
                run.log_line(&format!("[launcher] Signed in as {} (Minecraft login valid for {} more minutes)", a.name, mins));
            }
            None => return Err(auth::sign_in_required()),
        }
        run.log_line(&format!(
            "[launcher] System: {} {}. Game files: Minecraft {} ({}), {} libraries present. Java: {}",
            std::env::consts::OS,
            std::env::consts::ARCH,
            inst.mc,
            if inst.loader.is_empty() { "vanilla" } else { inst.loader.as_str() },
            plan.classpath.len(),
            plan.java
        ));
        let gd = self.game_dir(&inst.id);
        fs::create_dir_all(&gd)?;
        let natives = self.inst_dir(&inst.id).join("natives");
        let _ = fs::remove_dir_all(&natives);
        fs::create_dir_all(&natives)?;
        for n in &plan.natives {
            extract_natives(n, &natives)
                .map_err(|e| Error::new(format!("could not unpack native libraries: {}", e)))?;
        }
        let mut args = self.build_args(inst, plan, &natives.to_string_lossy());
        // game arguments for this start only (the Developer menu uses this to rejoin a world)
        args.extend(run.take_extra_args());
        let mut cmd = Command::new(&plan.java);
        cmd.args(&args).current_dir(&gd).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
        if crate::blitzclient::is_client_instance(inst) {
            // the exact command, so the Blitz Loader's "Restart to apply" can start the same game again
            // (Windows does not tell a program its own arguments)
            let mut line = vec![plan.java.clone()];
            line.extend(args.iter().cloned());
            if let Ok(json) = serde_json::to_string(&line) {
                cmd.env("BLITZ_RELAUNCH", json);
            }
        }
        self.spawn_game(cmd, inst, run, &format!("Minecraft {} with {}", inst.mc, plan.java))
    }

    /// Start the prepared game process and watch it until it exits.
    pub fn spawn_game(&self, mut cmd: Command, inst: &Instance, run: &Arc<Run>, desc: &str) -> Result<()> {
        hide_window(&mut cmd);
        run.log_line(&format!("[launcher] Starting {}", desc));
        let mut child = cmd.spawn().map_err(|e| Error::new(format!("could not start the game: {}", e)))?;
        let stdout = child.stdout.take();
        let stderr = child.stderr.take();
        let pid = child.id();
        {
            *run.child.lock().unwrap() = Some(child);
            let mut r = run.inner.lock().unwrap();
            r.state = "running".into();
            r.phase = String::new();
            r.stopped = false;
        }
        // every connection the game opens or closes shows up in its console, with where it goes
        crate::connmon::watch(pid, run.clone());
        // this instance's own logo in the taskbar (it takes the game a while to open its window)
        crate::windowicon::apply_later(self, inst, pid, run.clone());

        let mut saved = inst.clone();
        saved.last_played = now_ms();
        let _ = self.save_instance(&saved);

        fn pipe<R: Read + Send + 'static>(r: R, run: Arc<Run>) -> std::thread::JoinHandle<()> {
            std::thread::spawn(move || {
                let mut br = BufReader::with_capacity(64 * 1024, r);
                let mut buf: Vec<u8> = Vec::new();
                loop {
                    buf.clear();
                    match br.read_until(b'\n', &mut buf) {
                        Ok(0) | Err(_) => return,
                        Ok(_) => run.log_line(&String::from_utf8_lossy(&buf)),
                    }
                }
            })
        }
        let mut readers = Vec::new();
        if let Some(o) = stdout {
            readers.push(pipe(o, run.clone()));
        }
        if let Some(e) = stderr {
            readers.push(pipe(e, run.clone()));
        }
        let run2 = run.clone();
        let marker = self.inst_dir(&inst.id).join("installed.txt");
        std::thread::spawn(move || {
            let code: i32;
            loop {
                let done = {
                    let mut g = run2.child.lock().unwrap();
                    match g.as_mut() {
                        Some(c) => match c.try_wait() {
                            Ok(Some(st)) => Some(st.code().unwrap_or(-1)),
                            Ok(None) => None,
                            Err(_) => Some(-1),
                        },
                        None => Some(-1),
                    }
                };
                if let Some(c) = done {
                    code = c;
                    break;
                }
                std::thread::sleep(Duration::from_millis(200));
            }
            for h in readers {
                let _ = h.join();
            }
            run2.log_line(&format!("[launcher] Game exited with code {}", code));
            *run2.child.lock().unwrap() = None;
            let mut r = run2.inner.lock().unwrap();
            r.state = "idle".into();
            if code != 0 && !r.stopped {
                let tail: Vec<String> = r.logs.iter().rev().take(400).cloned().collect();
                r.err = match diagnose_crash(&tail) {
                    Some(d) => {
                        if d.reinstall {
                            // the card goes back to Install
                            let _ = fs::remove_file(&marker);
                        }
                        format!("{} (exit code {}.)", d.message, code)
                    }
                    None => format!("Minecraft closed unexpectedly (exit code {}). Open the console to see why.", code),
                };
            }
        });
        Ok(())
    }

    /// Prepare the instance (downloads) and, if `play` is true, launch it.
    pub fn start_job(self: &Arc<Self>, id: &str, play: bool) -> Result<()> {
        if !self.signed_in() {
            return Err(auth::sign_in_required());
        }
        let inst = self.load_instance(id)?;
        let run = self.run_for(id);
        {
            let mut r = run.inner.lock().unwrap();
            if r.state != "idle" {
                return Err(Error::coded("busy", "this instance is already busy"));
            }
            r.state = "installing".into();
            r.phase = "Starting".into();
            r.err = String::new();
            r.done = 0;
            r.total = 0;
        }
        run.log_line(&format!("[launcher] ---- {} ----", clock()));
        let app = self.clone();
        std::thread::spawn(move || {
            if crate::rustclient::is_rust_client(&inst.loader) {
                app.run_rust_job(&inst, &run, play);
                return;
            }
            if crate::bedrock::is_bedrock(&inst.loader) {
                app.run_bedrock_job(&inst, &run, play);
                return;
            }
            if play {
                // mods installed through Blitz move to the version offered for this game version (when switched on)
                app.auto_update_mods(&inst, &run);
            }
            let mut res = app.prepare(&inst, &run);
            if play {
                if let Ok(plan) = res.as_mut() {
                    match app.fresh_account() {
                        Ok(acct) => plan.acct = Some(acct),
                        Err(e) => {
                            run.fail(&e);
                            return;
                        }
                    }
                }
                if let Ok(plan) = res {
                    if let Err(e) = app.start(&inst, &plan, &run) {
                        run.fail(&e);
                    }
                    return;
                }
            }
            match res {
                Err(e) => run.fail(&e),
                Ok(_) => {
                    run.log_line("[launcher] Ready to play.");
                    let mut r = run.inner.lock().unwrap();
                    r.state = "idle".into();
                    r.phase = String::new();
                }
            }
        });
        Ok(())
    }

    pub fn stop(&self, id: &str) {
        let run = self.run_for(id);
        // Windows starts Bedrock, not Blitz, so there is no child process to kill
        if run.status().state == "running" && self.load_instance(id).map(|i| crate::bedrock::is_bedrock(&i.loader)).unwrap_or(false) {
            crate::bedrock::kill();
            return;
        }
        let mut g = run.child.lock().unwrap();
        if let Some(c) = g.as_mut() {
            run.inner.lock().unwrap().stopped = true;
            let _ = c.kill();
        }
    }
}

fn clock() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let s = secs % 86400;
    format!("{:02}:{:02}:{:02} UTC", s / 3600, (s / 60) % 60, s % 60)
}

#[cfg(windows)]
pub(crate) fn hide_window(cmd: &mut Command) {
    use std::os::windows::process::CommandExt;
    cmd.creation_flags(0x08000000);
}
#[cfg(not(windows))]
pub(crate) fn hide_window(_cmd: &mut Command) {}

/// What a crash most likely means, read from the end of the game's log.
pub struct Diagnosis {
    pub message: String,
    /// The game files (or Java) are the problem, so installing again is the fix.
    pub reinstall: bool,
}

pub fn diagnose_crash(lines: &[String]) -> Option<Diagnosis> {
    let has = |needles: &[&str]| lines.iter().any(|l| needles.iter().any(|n| l.contains(n)));
    let d = |m: &str, r: bool| Some(Diagnosis { message: m.to_string(), reinstall: r });
    if has(&["Invalid session", "Failed to verify username", "Multiplayer is disabled", "authentication servers are down", "Status: 401"]) {
        return d("Minecraft did not accept your sign-in. This is a sign-in problem, not an install problem: open the Account page, sign out, sign in again and press Play", false);
    }
    if has(&["UnsupportedClassVersionError", "requires Java", "wrong Java"]) {
        return d("This Java is too old for this version of Minecraft. Clear the Java path in Settings so Blitz downloads the right one, then Install again", true);
    }
    if has(&["Could not find or load main class", "NoClassDefFoundError: net/minecraft", "Error: Unable to access jarfile", "ZipException", "invalid LOC header", "Invalid or corrupt jarfile"]) {
        return d("Some game files are missing or damaged. This is an install problem: press Install to download them again", true);
    }
    if has(&["UnsatisfiedLinkError", "Failed to locate library", "Failed to load library", "GLFW error", "libGL", "OpenGL", "GLXBadFBConfig", "no suitable video mode"]) {
        return d("The game could not start your graphics. Install or update your graphics drivers (on Linux: your GPU's OpenGL driver, for example mesa or the NVIDIA driver) and try again", false);
    }
    if has(&["OutOfMemoryError", "Could not reserve enough space"]) {
        return d("The game ran out of memory. Lower the instance's memory in Options, or close other programs", false);
    }
    if has(&["Incompatible mod set", "Mixin apply failed", "Mod resolution failed", "requires version", "depends on"]) {
        return d("A mod does not fit this Minecraft or Fabric version. Open Mods, remove the newest mod you added and try again", false);
    }
    None
}

/// Replace every `${name}` with its value (unknown names become empty).
pub fn subst(s: &str, vars: &HashMap<&str, String>) -> String {
    let mut out = String::new();
    let mut rest = s;
    while let Some(i) = rest.find("${") {
        out.push_str(&rest[..i]);
        let after = &rest[i + 2..];
        match after.find('}') {
            Some(j)
                if after[..j].chars().all(|c| c.is_ascii_alphabetic() || c == '_') && !after[..j].is_empty() =>
            {
                out.push_str(vars.get(&after[..j]).map(|v| v.as_str()).unwrap_or(""));
                rest = &after[j + 1..];
            }
            _ => {
                out.push_str("${");
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

pub fn expand_args(entries: &[ArgEntry], vars: &HashMap<&str, String>) -> Vec<String> {
    let mut out = Vec::new();
    for e in entries {
        if !rules_allow(&e.rules) {
            continue;
        }
        for v in &e.value {
            out.push(subst(v, vars));
        }
    }
    out
}

fn extract_natives(n: &NativeJar, dir: &Path) -> Result<()> {
    let mut zr = zip::ZipArchive::new(fs::File::open(&n.path)?)?;
    let mut ex: Vec<String> = vec!["META-INF/".to_string()];
    ex.extend(n.exclude.iter().cloned());
    'next: for i in 0..zr.len() {
        let mut f = zr.by_index(i)?;
        if f.is_dir() {
            continue;
        }
        let name = f.name().to_string();
        for p in &ex {
            if name.starts_with(p.as_str()) {
                continue 'next;
            }
        }
        let dst = util::safe_join(dir, &name)?;
        if let Some(parent) = dst.parent() {
            fs::create_dir_all(parent)?;
        }
        let mut out = fs::File::create(&dst)?;
        std::io::copy(&mut f, &mut out)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crashes_are_sorted_into_sign_in_install_and_system_problems() {
        let log = |s: &str| vec![s.to_string()];
        let d = diagnose_crash(&log("Caused by: com.mojang.authlib.exceptions.InvalidCredentialsException: Invalid session (Try restarting your game)")).unwrap();
        assert!(d.message.contains("sign-in") && !d.reinstall);
        let d = diagnose_crash(&log("Error: Could not find or load main class net.fabricmc.loader.impl.launch.knot.KnotClient")).unwrap();
        assert!(d.reinstall);
        let d = diagnose_crash(&log("java.lang.UnsatisfiedLinkError: Failed to locate library: liblwjgl.so")).unwrap();
        assert!(d.message.contains("graphics") && !d.reinstall);
        assert!(diagnose_crash(&log("something else entirely")).is_none());
    }

    #[test]
    fn maven() {
        assert_eq!(maven_path("net.fabricmc:fabric-loader:0.15.0"), "net/fabricmc/fabric-loader/0.15.0/fabric-loader-0.15.0.jar");
        assert_eq!(
            maven_path("org.lwjgl:lwjgl:3.3.3:natives-linux"),
            "org/lwjgl/lwjgl/3.3.3/lwjgl-3.3.3-natives-linux.jar"
        );
        assert_eq!(lib_key("org.lwjgl:lwjgl:3.3.3:natives-linux"), "org.lwjgl:lwjgl:natives-linux");
    }

    #[test]
    fn substitution() {
        let mut v: HashMap<&str, String> = HashMap::new();
        v.insert("a", "X".into());
        assert_eq!(subst("--p=${a}/${missing}/z", &v), "--p=X//z");
        assert_eq!(subst("no vars", &v), "no vars");
    }

    #[test]
    fn rules() {
        let allow_linux: Rule = serde_json::from_str(r#"{"action":"allow","os":{"name":"linux"}}"#).unwrap();
        let allow_win: Rule = serde_json::from_str(r#"{"action":"allow","os":{"name":"windows"}}"#).unwrap();
        assert!(rules_allow(&[]));
        assert_eq!(rules_allow(&[allow_win]), os_name() == "windows");
        assert_eq!(rules_allow(&[allow_linux]), os_name() == "linux");
        let feat: Rule = serde_json::from_str(r#"{"action":"allow","features":{"is_demo_user":true}}"#).unwrap();
        assert!(!rules_allow(&[feat]));
    }

    #[test]
    fn arg_entries() {
        let a: Arguments = serde_json::from_str(
            r#"{"game":["--x",{"rules":[{"action":"allow","features":{"has_x":true}}],"value":["--y","1"]}],"jvm":[{"rules":[{"action":"allow","os":{"name":"linux"}}],"value":"-Dz=1"}]}"#,
        )
        .unwrap();
        assert_eq!(a.game.len(), 2);
        assert_eq!(a.game[1].value, vec!["--y", "1"]);
        assert_eq!(a.jvm[0].value, vec!["-Dz=1"]);
    }

    #[test]
    fn merging() {
        let p: VersionJson = serde_json::from_str(r#"{"id":"1.21","mainClass":"a.B","libraries":[{"name":"x:y:1"}]}"#).unwrap();
        let c: VersionJson = serde_json::from_str(r#"{"id":"fab","mainClass":"c.D","libraries":[{"name":"p:q:2"}]}"#).unwrap();
        let m = merge_versions(&p, &c);
        assert_eq!(m.main_class, "c.D");
        assert_eq!(m.libraries[0].name, "p:q:2");
        assert_eq!(m.libraries.len(), 2);
    }
}

#[cfg(test)]
mod forge_merge_tests {
    use super::*;

    #[test]
    fn legacy_forge_replaces_arguments_and_keeps_vanilla_assets() {
        let p: VersionJson = serde_json::from_str(
            r#"{"id":"1.12.2","mainClass":"net.minecraft.client.main.Main","minecraftArguments":"--username ${auth_player_name}","assetIndex":{"id":"1.12"},"libraries":[{"name":"a:b:1"}]}"#,
        )
        .unwrap();
        let c: VersionJson = serde_json::from_str(
            r#"{"id":"1.12.2-forge-14.23.5.2860","inheritsFrom":"1.12.2","mainClass":"net.minecraft.launchwrapper.Launch","minecraftArguments":"--username ${auth_player_name} --tweakClass net.minecraftforge.fml.common.launcher.FMLTweaker","libraries":[{"name":"net.minecraft:launchwrapper:1.12"}]}"#,
        )
        .unwrap();
        let m = merge_versions(&p, &c);
        assert_eq!(m.main_class, "net.minecraft.launchwrapper.Launch");
        assert!(m.minecraft_arguments.contains("FMLTweaker"));
        assert_eq!(m.asset_index.id, "1.12");
        assert_eq!(m.libraries[0].name, "net.minecraft:launchwrapper:1.12");
    }

    #[test]
    fn modern_forge_args_expand() {
        let mut vars: HashMap<&str, String> = HashMap::new();
        vars.insert("library_directory", "/lib".into());
        vars.insert("classpath_separator", ":".into());
        vars.insert("version_name", "1.20.1-forge-47.3.0".into());
        let a: Arguments = serde_json::from_str(
            r#"{"jvm":["-DignoreList=bootstraplauncher,${version_name}.jar","-DlibraryDirectory=${library_directory}","-p","${library_directory}/a.jar${classpath_separator}${library_directory}/b.jar"],"game":["--launchTarget","forgeclient"]}"#,
        )
        .unwrap();
        let j = expand_args(&a.jvm, &vars);
        assert_eq!(j[0], "-DignoreList=bootstraplauncher,1.20.1-forge-47.3.0.jar");
        assert_eq!(j[3], "/lib/a.jar:/lib/b.jar");
    }
}

#[cfg(test)]
mod install_tests {
    use super::*;

    #[test]
    fn an_instance_is_installed_only_for_this_system_and_version() {
        let root = std::env::temp_dir().join(format!("blitz-inst-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let app = App::new(root.clone());
        let mut inst = Instance { id: "t1".into(), mc: "1.21.1".into(), loader: "fabric".into(), loader_version: "0.16.0".into(), ..Default::default() };
        fs::create_dir_all(app.inst_dir("t1")).unwrap();
        assert!(!app.is_installed(&inst));
        app.mark_installed(&inst);
        assert!(app.is_installed(&inst));
        inst.mc = "1.21.4".into();
        assert!(!app.is_installed(&inst), "changing the version needs a new install");
        inst.mc = "1.21.1".into();
        fs::write(app.inst_dir("t1").join("installed.txt"), "windows|x86_64|1.21.1|fabric|0.16.0").unwrap();
        if std::env::consts::OS != "windows" {
            assert!(!app.is_installed(&inst), "an install made on another system does not count");
        }
        let _ = fs::remove_dir_all(&root);
    }
}
