//! Blitz Client: the in-game Fabric mod (`blitz-client/` in the repository), set up and started
//! from the launcher's client mode.
//!
//! Pressing Play there makes (once) a normal Fabric instance called "Blitz Client", makes sure
//! Fabric API and the client mod are in it, writes the person's client settings next to it, and
//! starts it through the usual launch path. The mod reads `config/blitzclient.json`; switching a
//! module in the in-game menu writes the same file, and `pull` brings those changes back here.
//!
//! Alongside the mod it installs a set of well-known optimization mods (see `OPT_MODS`), chosen to
//! work together on this Minecraft version: VulkanMod or Sodium as the renderer (never both, they
//! conflict), plus Lithium, FerriteCore, ModernFix, Entity Culling, More Culling and Krypton.
//! Each is installed on a best-effort basis: one that has no build for this version is skipped and
//! reported, and never stops the game from launching.
//!
//! The mod jar is a release asset of this repository (`blitz-client.jar` plus a `.sha256`), built
//! by the release workflow. For development, a `blitz-client.jar` placed in the Blitz data folder
//! is used instead.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::app::{App, Instance, Run};
use crate::mods::ModEntry;
use crate::http;
use crate::util::{Error, Result};

/// Name of the instance the launcher keeps for the client.
pub const NAME: &str = "Blitz Client";
/// The Minecraft version the bundled mod is built for.
pub const MC: &str = "26.1.2";
/// Fabric API on Modrinth; the mod needs it.
pub const FABRIC_API: &str = "P7dR8mSH";
pub const JAR: &str = "blitz-client.jar";

/// The mod jar compiled into this launcher by the release build (empty in development builds).
static EMBEDDED: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/blitz-client.jar"));

static LAUNCHING: AtomicBool = AtomicBool::new(false);

/// True while a launch is being set up (so the Play button can wait).
pub fn launching() -> bool {
    LAUNCHING.load(Ordering::SeqCst)
}

pub fn is_client_instance(i: &Instance) -> bool {
    i.name == NAME && i.loader == "fabric"
}

/// Modules the in-game mod implements. The launcher offers more settings than the mod supports
/// so far; the rest are marked as planned in the UI.
pub const IN_GAME: [&str; 15] = [
    "fps", "cps", "coords", "direction", "clock", "memory", "speed", "day", "armor", "potions", "combo", "reach",
    "keystrokes", "sprint", "zoom",
];

pub fn in_game(id: &str) -> bool {
    IN_GAME.contains(&id)
}

/* ------------------------------------------------------------------ */
/* Optimization mods                                                   */
/* ------------------------------------------------------------------ */

/// Which renderer the client runs on.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Renderer {
    Vulkan,
    Sodium,
    Vanilla,
}

/// The renderer choices shown in settings (index 0 is "Automatic").
pub const RENDERER_LABELS: [&str; 4] = ["Automatic", "Vulkan", "Sodium", "Vanilla"];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum OptKind {
    /// Installed only while this renderer is the one in use.
    Renderer(Renderer),
    /// On by default; the person can switch it off.
    Core,
    /// Off by default because it is still experimental.
    Experimental,
}

pub struct OptMod {
    pub key: &'static str,
    /// Modrinth project id (checked against Modrinth's own pages).
    pub project: &'static str,
    pub name: &'static str,
    pub desc: &'static str,
    pub kind: OptKind,
}

/// The optimization mods Blitz Client can install. Project ids are Modrinth's.
pub const OPT_MODS: [OptMod; 9] = [
    OptMod {
        key: "vulkanmod",
        project: "JYQhtZtO",
        name: "VulkanMod",
        desc: "A Vulkan renderer: much faster chunk loading and lower CPU use. Needs a Vulkan 1.2 graphics card.",
        kind: OptKind::Renderer(Renderer::Vulkan),
    },
    OptMod {
        key: "sodium",
        project: "AANobbMI",
        name: "Sodium",
        desc: "The standard fast renderer for any graphics card. Used instead of VulkanMod when there is no Vulkan.",
        kind: OptKind::Renderer(Renderer::Sodium),
    },
    OptMod {
        key: "lithium",
        project: "gvQqBUqZ",
        name: "Lithium",
        desc: "Smoother game logic: physics, mob AI and block updates.",
        kind: OptKind::Core,
    },
    OptMod {
        key: "ferritecore",
        project: "uXXizFIs",
        name: "FerriteCore",
        desc: "Uses noticeably less memory.",
        kind: OptKind::Core,
    },
    OptMod {
        key: "modernfix",
        project: "nmDcB62a",
        name: "ModernFix",
        desc: "Faster startup, less memory and many small performance fixes.",
        kind: OptKind::Core,
    },
    OptMod {
        key: "entityculling",
        project: "NNAgCjsB",
        name: "Entity Culling",
        desc: "Skips drawing mobs and blocks you cannot see.",
        kind: OptKind::Core,
    },
    OptMod {
        key: "moreculling",
        project: "51shyZVL",
        name: "More Culling",
        desc: "Hides block faces that are never visible, for a higher frame rate.",
        kind: OptKind::Core,
    },
    OptMod {
        key: "krypton",
        project: "fQEb0iXm",
        name: "Krypton",
        desc: "A faster network stack for multiplayer.",
        kind: OptKind::Core,
    },
    OptMod {
        key: "c2me",
        project: "VSNURh3q",
        name: "C2ME",
        desc: "Generates and loads chunks on several CPU cores. Experimental: back up your worlds first.",
        kind: OptKind::Experimental,
    },
];

/// The person's optimization settings (part of the client settings file).
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Optimize {
    /// Install the optimization mods at all.
    pub enabled: bool,
    /// 0 = automatic (Vulkan when this computer has it, otherwise Sodium), 1 = Vulkan, 2 = Sodium, 3 = vanilla.
    pub renderer: usize,
    /// Per-mod switches that differ from the default (core mods on, experimental off).
    pub mods: BTreeMap<String, bool>,
}

impl Default for Optimize {
    fn default() -> Self {
        Optimize { enabled: true, renderer: 0, mods: BTreeMap::new() }
    }
}

/// What a mod ended up as after the last launch.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Default)]
#[serde(default)]
pub struct OptStatus {
    pub key: String,
    pub name: String,
    /// "installed", "unavailable" (no usable build for this version) or "off".
    pub state: String,
    pub detail: String,
}

pub fn resolved_renderer(o: &Optimize, vulkan_ok: bool) -> Renderer {
    match o.renderer {
        1 => Renderer::Vulkan,
        2 => Renderer::Sodium,
        3 => Renderer::Vanilla,
        _ => {
            if vulkan_ok {
                Renderer::Vulkan
            } else {
                Renderer::Sodium
            }
        }
    }
}

/// Whether `m` should be installed with these settings.
pub fn is_on(o: &Optimize, m: &OptMod, vulkan_ok: bool) -> bool {
    if !o.enabled {
        return false;
    }
    match m.kind {
        OptKind::Renderer(r) => resolved_renderer(o, vulkan_ok) == r,
        OptKind::Core => o.mods.get(m.key).copied().unwrap_or(true),
        OptKind::Experimental => o.mods.get(m.key).copied().unwrap_or(false),
    }
}

/// Does this computer have a Vulkan loader? (VulkanMod needs one; without it the game would not start.)
/// macOS has none, so it always uses Sodium.
pub fn vulkan_supported() -> bool {
    let win = std::env::var("SystemRoot").unwrap_or_else(|_| "C:\\Windows".into());
    vulkan_supported_with(std::env::consts::OS, &win, &|p| Path::new(p).exists())
}

pub fn vulkan_supported_with(os: &str, windir: &str, exists: &dyn Fn(&str) -> bool) -> bool {
    match os {
        "windows" => exists(&format!("{}\\System32\\vulkan-1.dll", windir.trim_end_matches(['\\', '/']))),
        "linux" => [
            "/usr/lib/x86_64-linux-gnu/libvulkan.so.1",
            "/usr/lib/aarch64-linux-gnu/libvulkan.so.1",
            "/lib/x86_64-linux-gnu/libvulkan.so.1",
            "/lib/aarch64-linux-gnu/libvulkan.so.1",
            "/usr/lib64/libvulkan.so.1",
            "/usr/lib/libvulkan.so.1",
            "/lib64/libvulkan.so.1",
        ]
        .iter()
        .any(|p| exists(p)),
        _ => false,
    }
}

/// The optimization settings inside a client settings document.
pub fn optimize_from_settings(cfg_json: &str) -> Optimize {
    serde_json::from_str::<serde_json::Value>(cfg_json)
        .ok()
        .and_then(|v| v.get("optimize").cloned())
        .and_then(|v| serde_json::from_value::<Optimize>(v).ok())
        .unwrap_or_default()
}

/// What preparing the instance's files found.
pub struct ClientFiles {
    /// Fabric API is installed, so the mods that need it can load.
    pub fabric_api: bool,
    /// Things that could not be set up. None of these stop the game from starting.
    pub notes: Vec<OptStatus>,
}

/// Dismisses the prompts a first start would otherwise wait on.
const FIRST_RUN_OPTIONS: &str = "onboardAccessibility:false\nskipMultiplayerWarning:true\ntutorialStep:none\njoinedFirstServer:true\n";

/// `--play-client` makes Blitz start in client mode and press Play by itself once signed in.
pub fn wants_auto_play<I: IntoIterator<Item = String>>(args: I) -> bool {
    args.into_iter().any(|a| a == "--play-client")
}

fn jar_urls() -> Option<(String, String)> {
    let repo = crate::updater::repo()?;
    let base = format!("https://github.com/{}/releases/latest/download", repo);
    Some((format!("{}/{}", base, JAR), format!("{}/{}.sha256", base, JAR)))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{:02x}", b)).collect()
}

/// A jar must at least be a zip file.
fn looks_like_jar(b: &[u8]) -> bool {
    b.len() > 1024 && b.starts_with(b"PK")
}

/// GitHub's list of this repository's releases, newest first.
fn releases_url() -> Option<String> {
    let repo = crate::updater::repo()?;
    Some(format!("https://api.github.com/repos/{}/releases?per_page=30", repo))
}

/// Find the newest release that has both the jar and its checksum, and download that. This covers a
/// newer launcher-only release (no mod attached) sitting on top of an older one that has it.
fn fetch_from_releases(api_url: &str) -> Result<Vec<u8>> {
    let body = http::get_limited(api_url, 4 * 1024 * 1024)?;
    let releases: serde_json::Value = serde_json::from_slice(&body).map_err(|_| Error::new("GitHub's release list could not be read."))?;
    let list = releases.as_array().ok_or_else(|| Error::new("GitHub's release list could not be read."))?;
    for r in list {
        if r.get("draft").and_then(|d| d.as_bool()).unwrap_or(false) {
            continue;
        }
        let assets = r.get("assets").and_then(|a| a.as_array()).cloned().unwrap_or_default();
        let find = |name: &str| {
            assets
                .iter()
                .find(|a| a.get("name").and_then(|n| n.as_str()) == Some(name))
                .and_then(|a| a.get("browser_download_url").and_then(|u| u.as_str()))
                .map(|u| u.to_string())
        };
        if let (Some(jar), Some(sum)) = (find(JAR), find(&format!("{}.sha256", JAR))) {
            return fetch_checked(&jar, &sum);
        }
    }
    Err(Error::new("None of this project's releases include the Blitz Client mod yet."))
}

/// Download a jar and its `.sha256`, and refuse it unless the two agree.
fn fetch_checked(url: &str, sum_url: &str) -> Result<Vec<u8>> {
    let sum_text = http::get_limited(sum_url, 4096)?;
    let want = String::from_utf8_lossy(&sum_text)
        .split_whitespace()
        .next()
        .map(|s| s.to_lowercase())
        .filter(|s| s.len() == 64 && s.chars().all(|c| c.is_ascii_hexdigit()))
        .ok_or_else(|| Error::new("The Blitz Client checksum file is not valid."))?;
    let bytes = http::get_limited(url, 32 * 1024 * 1024)?;
    if hex(&Sha256::digest(&bytes)) != want {
        return Err(Error::new("The downloaded Blitz Client did not match its checksum, so it was not installed."));
    }
    if !looks_like_jar(&bytes) {
        return Err(Error::new("The downloaded Blitz Client is not a valid jar file."));
    }
    Ok(bytes)
}

impl App {
    pub fn client_instance(&self) -> Option<Instance> {
        self.list_instances().into_iter().find(is_client_instance)
    }

    /// The settings file the mod reads, and the copy of what the launcher last wrote there.
    fn client_paths(&self, id: &str) -> (PathBuf, PathBuf) {
        let dir = self.game_dir(id).join("config");
        (dir.join("blitzclient.json"), dir.join(".blitzclient.sent.json"))
    }

    /// The mod jar's bytes. In order: a development copy in the data folder, the jar built into this
    /// launcher, and finally the checked download of the released jar.
    fn client_jar(&self) -> Result<Vec<u8>> {
        let dev = self.root.join(JAR);
        if dev.is_file() {
            let b = fs::read(&dev)?;
            if looks_like_jar(&b) {
                return Ok(b);
            }
            return Err(Error::new(format!("{} in the Blitz folder is not a valid jar file.", JAR)));
        }
        if looks_like_jar(EMBEDDED) {
            return Ok(EMBEDDED.to_vec());
        }
        let (url, sum_url) = jar_urls().ok_or_else(|| Error::new("This build of Blitz does not know where to download the client from."))?;
        // the latest release first, then any older release that has it
        let first = match fetch_checked(&url, &sum_url) {
            Ok(b) => return Ok(b),
            Err(e) => e,
        };
        if let Some(api) = releases_url() {
            if let Ok(b) = fetch_from_releases(&api) {
                return Ok(b);
            }
        }
        Err(Error::new(format!(
            "Could not get Blitz Client ({}). It ships with each release of Blitz; put a built {} in the Blitz folder to use it now.",
            first, JAR
        )))
    }

    /// Where the last optimization report is kept.
    fn report_path(&self, id: &str) -> PathBuf {
        self.inst_dir(id).join("blitz-optimization.json")
    }

    /// What the last launch did with each optimization mod (empty before the first launch).
    pub fn client_report(&self) -> Vec<OptStatus> {
        let Some(inst) = self.client_instance() else { return Vec::new() };
        fs::read(self.report_path(&inst.id)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
    }

    /// Bring the instance's optimization mods in line with `opt`: install what should be there,
    /// remove what should not (for example the other renderer). `install` fetches one project.
    /// Nothing here is fatal: a mod that cannot be installed is reported and skipped.
    fn ensure_optimization(&self, id: &str, opt: &Optimize, vulkan_ok: bool, run: &Run, pre: Vec<OptStatus>, install: &dyn Fn(&str) -> Result<()>) -> Vec<OptStatus> {
        let present: Vec<ModEntry> = self.list_mods(id).unwrap_or_default();
        let total = OPT_MODS.iter().filter(|m| is_on(opt, m, vulkan_ok)).count();
        let mut out = pre;
        let mut n = 0;
        for m in OPT_MODS.iter() {
            let have = present.iter().find(|e| e.project_id == m.project);
            let mut st = OptStatus { key: m.key.into(), name: m.name.into(), ..Default::default() };
            if !is_on(opt, m, vulkan_ok) {
                if let Some(e) = have {
                    let _ = self.remove_mod(id, &e.file);
                }
                st.state = "off".into();
            } else if have.is_some() {
                n += 1;
                st.state = "installed".into();
            } else {
                n += 1;
                run.set_phase(&format!("Installing {} ({}/{})", m.name, n, total), 0);
                match install(m.project) {
                    Ok(()) => st.state = "installed".into(),
                    Err(e) => {
                        run.log_line(&format!("[launcher] {} was not installed: {}", m.name, e));
                        st.state = "unavailable".into();
                        st.detail = e.to_string();
                    }
                }
            }
            out.push(st);
        }
        if let Ok(b) = serde_json::to_vec_pretty(&out) {
            let _ = fs::write(self.report_path(id), b);
        }
        out
    }

    /// An instance made for an older Minecraft version is moved to the current one in place
    /// (worlds and settings are kept; the mods that were built for the old version are removed and
    /// installed again for the new one).
    fn migrate_client_instance(&self, inst: Instance) -> Result<Instance> {
        if inst.mc == MC {
            return Ok(inst);
        }
        let m = self.manifest().map_err(|e| Error::new(format!("Could not reach Mojang's servers: {}", e)))?;
        let kind = m.versions.iter().find(|e| e.id == MC).map(|e| e.kind.clone()).ok_or_else(|| Error::new("Unknown Minecraft version."))?;
        let vers = self.loader_versions("fabric", MC)?;
        let v = vers
            .iter()
            .find(|v| v.recommended)
            .or_else(|| vers.iter().find(|v| v.stable))
            .or_else(|| vers.first())
            .ok_or_else(|| Error::new(format!("Fabric does not have a loader for Minecraft {} yet.", MC)))?;
        for e in self.list_mods(&inst.id).unwrap_or_default() {
            if e.project_id == FABRIC_API || OPT_MODS.iter().any(|m| m.project == e.project_id) {
                let _ = self.remove_mod(&inst.id, &e.file);
            }
        }
        let _ = fs::remove_file(self.inst_dir(&inst.id).join("blitz-client.version"));
        let mut inst = inst;
        inst.mc = MC.to_string();
        inst.mc_type = kind;
        inst.loader_version = v.id.clone();
        self.save_instance(&inst)?;
        Ok(inst)
    }

    /// Fabric API, the client jar, the settings file and first-run game options, all in place for the
    /// next launch. Only things that make launching impossible are errors: a missing mod jar or Fabric
    /// API is reported in the returned notes and the game starts anyway, without waiting for anyone.
    fn ensure_client_files(&self, id: &str, cfg_json: &str, run: &Run) -> Result<ClientFiles> {
        self.ensure_client_files_with(id, cfg_json, run, &|p| self.install_mod(id, p).map(|_| ()))
    }

    fn ensure_client_files_with(&self, id: &str, cfg_json: &str, run: &Run, install: &dyn Fn(&str) -> Result<()>) -> Result<ClientFiles> {
        let mut notes = Vec::new();
        let mods = self.mods_dir(id);
        fs::create_dir_all(&mods)?;
        let dest = mods.join(JAR);
        let marker = self.inst_dir(id).join("blitz-client.version");

        // Fabric API: everything below needs it, and Fabric refuses to start a game whose mods
        // are missing a dependency (it shows an error window and waits), so without it we ship none of them
        let has_api = self
            .list_mods(id)
            .map(|m| {
                m.iter().any(|e| {
                    e.project_id == FABRIC_API || e.file.to_lowercase().starts_with("fabric-api") || e.title.to_lowercase() == "fabric api"
                })
            })
            .unwrap_or(false);
        let mut fabric_api = has_api;
        if !has_api {
            run.set_phase("Installing Fabric API", 0);
            match install(FABRIC_API) {
                Ok(()) => fabric_api = true,
                Err(e) => {
                    run.log_line(&format!("[launcher] Fabric API could not be installed: {}", e));
                    notes.push(OptStatus { key: "fabric-api".into(), name: "Fabric API".into(), state: "unavailable".into(), detail: e.to_string() });
                }
            }
        }

        if !fabric_api {
            // start as plain Fabric: take out what would fail to load
            let _ = fs::remove_file(&dest);
            let _ = fs::remove_file(&marker);
            notes.push(OptStatus {
                key: "blitzclient".into(),
                name: "Blitz Client".into(),
                state: "unavailable".into(),
                detail: "needs Fabric API".into(),
            });
        } else {
            // the client jar: replaced when the launcher changes version, or when a development copy differs
            let dev = self.root.join(JAR).is_file();
            let current = fs::read_to_string(&marker).map(|s| s.trim() == crate::updater::VERSION).unwrap_or(false);
            if dev || !dest.is_file() || !current {
                run.set_phase("Getting Blitz Client", 0);
                match self.client_jar() {
                    Ok(bytes) => {
                        let tmp = mods.join(format!("{}.part", JAR));
                        fs::write(&tmp, &bytes)?;
                        fs::rename(&tmp, &dest)?;
                        fs::write(&marker, crate::updater::VERSION)?;
                    }
                    Err(e) => {
                        run.log_line(&format!("[launcher] {}", e));
                        // an older copy that is already installed still works; without any, start without the mod
                        if !dest.is_file() {
                            notes.push(OptStatus { key: "blitzclient".into(), name: "Blitz Client".into(), state: "unavailable".into(), detail: e.to_string() });
                        }
                    }
                }
            }
        }

        // the settings
        let (cfg, sent) = self.client_paths(id);
        if let Some(dir) = cfg.parent() {
            fs::create_dir_all(dir)?;
        }
        fs::write(&cfg, cfg_json)?;
        fs::write(&sent, cfg_json)?;

        self.seed_options(id);
        Ok(ClientFiles { fabric_api, notes })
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
    pub fn launch_client(self: &std::sync::Arc<Self>, cfg_json: &str) -> Result<()> {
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

        let inst = match self.client_instance() {
            Some(i) => {
                if self.run_for(&i.id).status().state != "idle" {
                    return Err(Error::new("Blitz Client is already starting or running."));
                }
                i
            }
            None => {
                let vers = self.loader_versions("fabric", MC)?;
                let v = vers
                    .iter()
                    .find(|v| v.recommended)
                    .or_else(|| vers.iter().find(|v| v.stable))
                    .or_else(|| vers.first())
                    .ok_or_else(|| Error::new(format!("Fabric does not have a loader for Minecraft {} yet.", MC)))?;
                self.create_instance(NAME, MC, "fabric", &v.id, 0)?
            }
        };
        let run = self.run_for(&inst.id);
        // creating the instance starts its download in the background; wait for that to finish
        self.wait_idle(&inst.id)?;
        let inst = self.migrate_client_instance(inst)?;
        {
            let mut r = run.inner.lock().unwrap();
            r.state = "installing".into();
            r.phase = "Setting up Blitz Client".into();
            r.err = String::new();
            r.done = 0;
            r.total = 0;
        }
        run.log_line("[launcher] Setting up Blitz Client");
        let files = match self.ensure_client_files(&inst.id, cfg_json, &run) {
            Ok(f) => f,
            Err(e) => {
                run.fail(&e);
                return Err(e);
            }
        };
        let mut opt = optimize_from_settings(cfg_json);
        if !files.fabric_api {
            // without Fabric API, mods that need it would stop the game from loading
            opt.enabled = false;
        }
        let id = inst.id.clone();
        let res = self.ensure_optimization(&id, &opt, vulkan_supported(), &run, files.notes, &|p| self.install_mod(&id, p).map(|_| ()));
        let missing = res.iter().filter(|r| r.state == "unavailable").count();
        if missing > 0 {
            run.log_line(&format!("[launcher] {} mod(s) could not be set up for Minecraft {}; starting the game without them", missing, MC));
        }
        {
            let mut r = run.inner.lock().unwrap();
            r.state = "idle".into();
            r.phase = String::new();
        }
        self.start_job(&inst.id, true)
    }

    /// Changes made in the in-game menu since the launcher last wrote the settings, if any.
    /// Returns the new settings text once; the next call returns None until something changes again.
    pub fn client_pull(&self) -> Option<String> {
        let inst = self.client_instance()?;
        let (cfg, sent) = self.client_paths(&inst.id);
        let now = fs::read_to_string(&cfg).ok()?;
        let before = fs::read_to_string(&sent).ok()?;
        if now == before {
            return None;
        }
        let _ = fs::write(&sent, &now);
        Some(now)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_in_game_module_exists_in_the_settings_table() {
        for id in IN_GAME {
            assert!(crate::gui::client_view_defs::def(id).is_some(), "{id}");
        }
    }

    #[test]
    fn jar_check() {
        assert!(!looks_like_jar(b"PK"));
        assert!(!looks_like_jar(&vec![0u8; 4096]));
        let mut ok = b"PK".to_vec();
        ok.extend(vec![0u8; 2000]);
        assert!(looks_like_jar(&ok));
    }

    #[test]
    fn hex_is_lowercase_padded() {
        assert_eq!(hex(&[0, 15, 255]), "000fff");
    }

    use std::io::{Read, Write};
    use std::net::TcpListener;

    fn temp_root(tag: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!("blitz-test-{}-{}-{}", tag, std::process::id(), crate::app::now_ms()));
        let _ = fs::remove_dir_all(&p);
        fs::create_dir_all(&p).unwrap();
        p
    }

    fn fake_jar() -> Vec<u8> {
        let mut b = b"PK\x03\x04".to_vec();
        b.extend((0..3000u32).map(|i| (i % 251) as u8));
        b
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

    #[test]
    fn download_accepts_a_matching_checksum() {
        let jar = fake_jar();
        let sum = format!("{}  blitz-client.jar\n", hex(&Sha256::digest(&jar)));
        let base = serve(vec![("/j.jar", jar.clone()), ("/j.jar.sha256", sum.into_bytes())], 2);
        let got = fetch_checked(&format!("{}/j.jar", base), &format!("{}/j.jar.sha256", base)).unwrap();
        assert_eq!(got, jar);
    }

    #[test]
    fn download_refuses_a_wrong_checksum() {
        let jar = fake_jar();
        let base = serve(vec![("/j.jar", jar), ("/j.jar.sha256", format!("{}\n", "0".repeat(64)).into_bytes())], 2);
        let err = fetch_checked(&format!("{}/j.jar", base), &format!("{}/j.jar.sha256", base)).unwrap_err().to_string();
        assert!(err.contains("checksum"), "{err}");
    }

    #[test]
    fn download_refuses_a_missing_release() {
        let base = serve(vec![], 1);
        assert!(fetch_checked(&format!("{}/j.jar", base), &format!("{}/j.jar.sha256", base)).is_err());
    }

    #[test]
    fn download_refuses_something_that_is_not_a_jar() {
        let junk = vec![b'x'; 5000];
        let sum = hex(&Sha256::digest(&junk));
        let base = serve(vec![("/j.jar", junk), ("/j.jar.sha256", sum.into_bytes())], 2);
        assert!(fetch_checked(&format!("{}/j.jar", base), &format!("{}/j.jar.sha256", base)).is_err());
    }

    /// The whole "click Play" preparation, minus the network parts: the jar, the settings file and
    /// the marker end up in the right places, and in-game changes are noticed exactly once.
    #[test]
    fn preparing_the_instance_installs_everything_and_syncs_back() {
        let root = temp_root("prep");
        let app = App::new(root.clone());
        let inst = Instance { id: "blitz-client".into(), name: NAME.into(), mc: MC.into(), loader: "fabric".into(), ..Default::default() };
        app.save_instance(&inst).unwrap();
        assert!(app.client_instance().is_some());
        // Fabric API already present (the real flow downloads it from Modrinth)
        fs::create_dir_all(app.mods_dir("blitz-client")).unwrap();
        fs::write(app.mods_dir("blitz-client").join("fabric-api-0.145.1+26.1.jar"), b"PK").unwrap();
        // a development jar stands in for the released one
        fs::write(root.join(JAR), fake_jar()).unwrap();

        let run = Run::new();
        app.ensure_client_files("blitz-client", "{\"modules\":{}}", &run).unwrap();

        let jar = app.mods_dir("blitz-client").join(JAR);
        assert_eq!(fs::read(&jar).unwrap(), fake_jar());
        assert!(!app.mods_dir("blitz-client").join(format!("{}.part", JAR)).exists());
        assert_eq!(fs::read_to_string(app.inst_dir("blitz-client").join("blitz-client.version")).unwrap(), crate::updater::VERSION);
        let (cfg, _) = app.client_paths("blitz-client");
        assert_eq!(fs::read_to_string(&cfg).unwrap(), "{\"modules\":{}}");
        // the game folder and the jar appear in the instance's mod list
        let titles: Vec<String> = app.list_mods("blitz-client").unwrap().into_iter().map(|m| m.title).collect();
        assert!(titles.iter().any(|t| t == "blitz-client"), "{titles:?}");

        // nothing changed in game yet
        assert!(app.client_pull().is_none());
        // the mod's menu rewrites the file
        fs::write(&cfg, "{\"modules\":{\"fps\":{\"enabled\":false}}}").unwrap();
        assert_eq!(app.client_pull().as_deref(), Some("{\"modules\":{\"fps\":{\"enabled\":false}}}"));
        assert!(app.client_pull().is_none(), "the same change must not be reported twice");

        // pressing Play again keeps the jar and rewrites the settings
        fs::remove_file(root.join(JAR)).unwrap();
        app.ensure_client_files("blitz-client", "{\"modules\":{\"fps\":{\"enabled\":true}}}", &run).ok();
        // (without a dev jar and without a released one this may fail to fetch, but only if the jar is missing)
        assert!(jar.is_file());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn a_deleted_jar_is_restored_on_the_next_play() {
        let root = temp_root("restore");
        let app = App::new(root.clone());
        let inst = Instance { id: "blitz-client".into(), name: NAME.into(), mc: MC.into(), loader: "fabric".into(), ..Default::default() };
        app.save_instance(&inst).unwrap();
        fs::create_dir_all(app.mods_dir("blitz-client")).unwrap();
        fs::write(app.mods_dir("blitz-client").join("fabric-api-1.jar"), b"PK").unwrap();
        fs::write(root.join(JAR), fake_jar()).unwrap();
        let run = Run::new();
        app.ensure_client_files("blitz-client", "{}", &run).unwrap();
        fs::remove_file(app.mods_dir("blitz-client").join(JAR)).unwrap();
        app.ensure_client_files("blitz-client", "{}", &run).unwrap();
        assert!(app.mods_dir("blitz-client").join(JAR).is_file());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn the_jar_built_into_the_launcher_is_valid_or_absent() {
        assert!(EMBEDDED.is_empty() || looks_like_jar(EMBEDDED));
        // when the build was given a jar (as the release build is), exactly that jar is inside
        if let Some(path) = option_env!("BLITZ_CLIENT_JAR") {
            assert_eq!(EMBEDDED, fs::read(path).unwrap().as_slice());
        }
    }

    /* ---------- optimization mods ---------- */

    fn opt(enabled: bool, renderer: usize) -> Optimize {
        Optimize { enabled, renderer, mods: BTreeMap::new() }
    }

    #[test]
    fn catalog_has_unique_keys_and_well_formed_modrinth_ids() {
        let mut keys: Vec<_> = OPT_MODS.iter().map(|m| m.key).collect();
        keys.sort();
        keys.dedup();
        assert_eq!(keys.len(), OPT_MODS.len());
        let mut ids: Vec<_> = OPT_MODS.iter().map(|m| m.project).collect();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), OPT_MODS.len(), "two entries share a project id");
        for m in OPT_MODS.iter() {
            assert_eq!(m.project.len(), 8, "{}", m.key);
            assert!(m.project.chars().all(|c| c.is_ascii_alphanumeric()), "{}", m.key);
        }
        assert_eq!(OPT_MODS.iter().filter(|m| matches!(m.kind, OptKind::Renderer(_))).count(), 2);
    }

    #[test]
    fn vulkanmod_and_sodium_are_never_installed_together() {
        for enabled in [true, false] {
            for renderer in 0..=4 {
                for vulkan in [true, false] {
                    let o = opt(enabled, renderer);
                    let on: Vec<_> = OPT_MODS.iter().filter(|m| matches!(m.kind, OptKind::Renderer(_)) && is_on(&o, m, vulkan)).map(|m| m.key).collect();
                    assert!(on.len() <= 1, "{enabled} {renderer} {vulkan}: {on:?}");
                    if enabled && renderer != 3 {
                        assert_eq!(on.len(), 1, "a renderer must be chosen: {enabled} {renderer} {vulkan}");
                    }
                }
            }
        }
    }

    #[test]
    fn automatic_renderer_follows_the_computer() {
        assert_eq!(resolved_renderer(&opt(true, 0), true), Renderer::Vulkan);
        assert_eq!(resolved_renderer(&opt(true, 0), false), Renderer::Sodium);
        // an explicit choice always wins
        assert_eq!(resolved_renderer(&opt(true, 2), true), Renderer::Sodium);
        assert_eq!(resolved_renderer(&opt(true, 1), false), Renderer::Vulkan);
        assert_eq!(resolved_renderer(&opt(true, 3), true), Renderer::Vanilla);
    }

    #[test]
    fn defaults_are_core_on_experimental_off_and_overridable() {
        let mut o = opt(true, 0);
        let on = |o: &Optimize, key: &str| OPT_MODS.iter().find(|m| m.key == key).map(|m| is_on(o, m, true)).unwrap();
        for k in ["lithium", "ferritecore", "modernfix", "entityculling", "moreculling", "krypton"] {
            assert!(on(&o, k), "{k} should be on by default");
        }
        assert!(!on(&o, "c2me"), "the experimental chunk mod must be opt-in");
        o.mods.insert("lithium".into(), false);
        o.mods.insert("c2me".into(), true);
        assert!(!on(&o, "lithium") && on(&o, "c2me"));
        // the master switch beats everything
        o.enabled = false;
        assert!(OPT_MODS.iter().all(|m| !is_on(&o, m, true)));
    }

    #[test]
    fn vulkan_is_detected_per_operating_system() {
        let has = |want: &'static str| move |p: &str| p == want;
        assert!(vulkan_supported_with("windows", "C:\\Windows", &has("C:\\Windows\\System32\\vulkan-1.dll")));
        assert!(vulkan_supported_with("windows", "C:\\Windows\\", &has("C:\\Windows\\System32\\vulkan-1.dll")), "trailing slash");
        assert!(!vulkan_supported_with("windows", "C:\\Windows", &|_| false));
        assert!(vulkan_supported_with("linux", "", &has("/usr/lib/x86_64-linux-gnu/libvulkan.so.1")));
        assert!(vulkan_supported_with("linux", "", &has("/usr/lib64/libvulkan.so.1")));
        assert!(!vulkan_supported_with("linux", "", &|_| false));
        // macOS has no Vulkan loader, so it always falls back to Sodium
        assert!(!vulkan_supported_with("macos", "", &|_| true));
    }

    #[test]
    fn settings_without_optimization_use_the_defaults() {
        let o = optimize_from_settings("{\"modules\":{}}");
        assert!(o.enabled && o.renderer == 0);
        let o = optimize_from_settings("garbage");
        assert!(o.enabled);
        let o = optimize_from_settings("{\"optimize\":{\"enabled\":false,\"renderer\":2,\"mods\":{\"krypton\":false}}}");
        assert!(!o.enabled && o.renderer == 2 && o.mods["krypton"] == false);
    }

    /// Installing and removing, without the network: a fake installer stands in for Modrinth.
    #[test]
    fn reconcile_installs_missing_removes_the_other_renderer_and_survives_failures() {
        let root = temp_root("opt");
        let app = App::new(root.clone());
        let inst = Instance { id: "blitz-client".into(), name: NAME.into(), mc: MC.into(), loader: "fabric".into(), ..Default::default() };
        app.save_instance(&inst).unwrap();
        let mods = app.mods_dir("blitz-client");
        fs::create_dir_all(&mods).unwrap();
        // left over from an earlier launch: Sodium (the other renderer) and Lithium (already fine)
        fs::write(mods.join("sodium-old.jar"), b"PK").unwrap();
        fs::write(mods.join("lithium-old.jar"), b"PK").unwrap();
        fs::write(
            app.inst_dir("blitz-client").join("mods.json"),
            serde_json::json!({
                "AANobbMI": {"projectId": "AANobbMI", "title": "Sodium", "file": "sodium-old.jar", "managed": true},
                "gvQqBUqZ": {"projectId": "gvQqBUqZ", "title": "Lithium", "file": "lithium-old.jar", "managed": true}
            })
            .to_string(),
        )
        .unwrap();

        let tried = std::sync::Mutex::new(Vec::<String>::new());
        let install = |p: &str| -> Result<()> {
            tried.lock().unwrap().push(p.to_string());
            if p == "nmDcB62a" {
                Err(Error::new("no version of this mod works with Minecraft 26.1.2 on fabric"))
            } else {
                Ok(())
            }
        };
        let run = Run::new();
        let res = app.ensure_optimization("blitz-client", &opt(true, 0), true, &run, Vec::new(), &install);

        let tried = tried.lock().unwrap().clone();
        assert!(tried.contains(&"JYQhtZtO".to_string()), "VulkanMod should be installed on a Vulkan computer");
        assert!(!tried.contains(&"AANobbMI".to_string()), "Sodium must not be installed next to VulkanMod");
        assert!(!tried.contains(&"gvQqBUqZ".to_string()), "Lithium is already there");
        assert!(!tried.contains(&"VSNURh3q".to_string()), "experimental C2ME is off by default");
        assert!(!mods.join("sodium-old.jar").exists(), "the other renderer must be removed");
        assert!(mods.join("lithium-old.jar").exists(), "unchanged mods are left alone");

        let get = |k: &str| res.iter().find(|r| r.key == k).unwrap().clone();
        assert_eq!(get("vulkanmod").state, "installed");
        assert_eq!(get("sodium").state, "off");
        assert_eq!(get("lithium").state, "installed");
        assert_eq!(get("c2me").state, "off");
        let mf = get("modernfix");
        assert_eq!(mf.state, "unavailable", "a mod without a build is skipped, not fatal");
        assert!(mf.detail.contains("26.1.2"));
        // the report is kept for the settings page
        assert_eq!(app.client_report(), res);

        // switching to Sodium removes VulkanMod's jar again (simulate that it was installed)
        fs::write(mods.join("vulkanmod.jar"), b"PK").unwrap();
        fs::write(
            app.inst_dir("blitz-client").join("mods.json"),
            serde_json::json!({
                "JYQhtZtO": {"projectId": "JYQhtZtO", "title": "VulkanMod", "file": "vulkanmod.jar", "managed": true}
            })
            .to_string(),
        )
        .unwrap();
        let res = app.ensure_optimization("blitz-client", &opt(true, 2), true, &run, Vec::new(), &|_| Ok(()));
        assert!(!mods.join("vulkanmod.jar").exists());
        assert_eq!(res.iter().find(|r| r.key == "sodium").unwrap().state, "installed");
        // turning optimization off removes everything this launcher installed
        let res = app.ensure_optimization("blitz-client", &opt(false, 0), true, &run, Vec::new(), &|_| Ok(()));
        assert!(res.iter().all(|r| r.state == "off"));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn an_instance_already_on_the_right_version_is_not_touched() {
        let root = temp_root("mig");
        let app = App::new(root.clone());
        let inst = Instance { id: "blitz-client".into(), name: NAME.into(), mc: MC.into(), loader: "fabric".into(), loader_version: "0.20.1".into(), ..Default::default() };
        app.save_instance(&inst).unwrap();
        let same = app.migrate_client_instance(inst.clone()).unwrap();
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

    /* ---------- launching without anyone's help ---------- */

    fn client_instance_in(root: &PathBuf) -> std::sync::Arc<App> {
        let app = App::new(root.clone());
        app.save_instance(&Instance { id: "blitz-client".into(), name: NAME.into(), mc: MC.into(), loader: "fabric".into(), ..Default::default() }).unwrap();
        app
    }

    fn with_fabric_api(app: &App) {
        fs::create_dir_all(app.mods_dir("blitz-client")).unwrap();
        fs::write(app.mods_dir("blitz-client").join("fabric-api-0.155.4+26.1.2.jar"), b"PK").unwrap();
    }

    /// The case from the bug report: no mod jar anywhere. The game must still start.
    #[test]
    fn a_missing_mod_jar_does_not_stop_the_launch() {
        let root = temp_root("nojar");
        let app = client_instance_in(&root);
        with_fabric_api(&app);
        let run = Run::new();
        let files = app.ensure_client_files_with("blitz-client", "{\"x\":1}", &run, &|_| Ok(())).expect("must not be an error");
        assert!(files.fabric_api);
        let n = files.notes.iter().find(|n| n.key == "blitzclient").expect("the missing mod is reported");
        assert_eq!(n.state, "unavailable");
        assert!(!app.mods_dir("blitz-client").join(JAR).exists());
        // everything else was still prepared
        let (cfg, _) = app.client_paths("blitz-client");
        assert_eq!(fs::read_to_string(cfg).unwrap(), "{\"x\":1}");
        assert!(app.game_dir("blitz-client").join("options.txt").is_file());
        let _ = fs::remove_dir_all(&root);
    }

    /// Fabric refuses to start (with an error window that waits for a click) when a mod's
    /// dependency is missing, so without Fabric API nothing that needs it may be left installed.
    #[test]
    fn without_fabric_api_the_game_starts_as_plain_fabric() {
        let root = temp_root("noapi");
        let app = client_instance_in(&root);
        fs::create_dir_all(app.mods_dir("blitz-client")).unwrap();
        fs::write(root.join(JAR), fake_jar()).unwrap();
        // a Blitz jar from an earlier launch, now without Fabric API
        fs::write(app.mods_dir("blitz-client").join(JAR), fake_jar()).unwrap();
        fs::write(app.inst_dir("blitz-client").join("blitz-client.version"), crate::updater::VERSION).unwrap();
        let run = Run::new();
        let files = app
            .ensure_client_files_with("blitz-client", "{}", &run, &|_| Err(Error::new("Modrinth is unreachable")))
            .expect("must not be an error");
        assert!(!files.fabric_api);
        assert!(!app.mods_dir("blitz-client").join(JAR).exists(), "the Blitz jar needs Fabric API, so it must go");
        let keys: Vec<_> = files.notes.iter().map(|n| n.key.as_str()).collect();
        assert!(keys.contains(&"fabric-api") && keys.contains(&"blitzclient"), "{keys:?}");
        // and the launch step then turns the optimization mods off too
        fs::write(app.mods_dir("blitz-client").join("lithium.jar"), b"PK").unwrap();
        fs::write(
            app.inst_dir("blitz-client").join("mods.json"),
            serde_json::json!({"gvQqBUqZ": {"projectId": "gvQqBUqZ", "title": "Lithium", "file": "lithium.jar"}}).to_string(),
        )
        .unwrap();
        let off = Optimize { enabled: false, ..Default::default() };
        app.ensure_optimization("blitz-client", &off, true, &run, files.notes, &|_| Ok(()));
        assert!(!app.mods_dir("blitz-client").join("lithium.jar").exists());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn an_older_installed_jar_is_kept_when_refreshing_it_fails() {
        let root = temp_root("old");
        let app = client_instance_in(&root);
        with_fabric_api(&app);
        fs::write(app.mods_dir("blitz-client").join(JAR), b"PK-old-but-working").unwrap();
        fs::write(app.inst_dir("blitz-client").join("blitz-client.version"), "0.0.1").unwrap(); // from an older launcher
        let run = Run::new();
        let files = app.ensure_client_files_with("blitz-client", "{}", &run, &|_| Ok(())).unwrap();
        assert_eq!(fs::read(app.mods_dir("blitz-client").join(JAR)).unwrap(), b"PK-old-but-working");
        assert!(files.notes.iter().all(|n| n.key != "blitzclient"), "an installed copy means nothing is missing");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn first_run_options_skip_the_prompts_and_never_overwrite_the_players_own() {
        let root = temp_root("opts");
        let app = client_instance_in(&root);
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

    /// Like `serve`, but the pages can refer to the server's own address.
    fn serve_with(n: usize, routes: impl FnOnce(&str) -> Vec<(String, Vec<u8>)> + Send + 'static) -> String {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", l.local_addr().unwrap());
        let b2 = base.clone();
        std::thread::spawn(move || {
            let routes = routes(&b2);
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
        base
    }

    /// The situation in the bug report, one level up: the newest release has no mod attached, an older one does.
    #[test]
    fn the_mod_is_found_in_an_older_release_when_the_latest_has_none() {
        let jar = fake_jar();
        let sum = format!("{}  blitz-client.jar\n", hex(&Sha256::digest(&jar)));
        let (j2, s2) = (jar.clone(), sum.clone());
        let base = serve_with(3, move |base| {
            let rel = serde_json::json!([
                {"tag_name": "v0.5.6.2", "draft": false, "assets": [{"name": "blitz-launcher-windows-x86_64.zip", "browser_download_url": format!("{base}/x.zip")}]},
                {"tag_name": "v0.5.7-draft", "draft": true, "assets": [
                    {"name": "blitz-client.jar", "browser_download_url": format!("{base}/draft.jar")},
                    {"name": "blitz-client.jar.sha256", "browser_download_url": format!("{base}/draft.sha")}]},
                {"tag_name": "v0.5.6", "draft": false, "assets": [
                    {"name": "blitz-client.jar", "browser_download_url": format!("{base}/old.jar")},
                    {"name": "blitz-client.jar.sha256", "browser_download_url": format!("{base}/old.sha")}]}
            ]);
            vec![("/releases".into(), rel.to_string().into_bytes()), ("/old.jar".into(), j2), ("/old.sha".into(), s2.into_bytes())]
        });
        assert_eq!(fetch_from_releases(&format!("{}/releases", base)).unwrap(), jar);
    }

    #[test]
    fn no_release_with_the_mod_is_a_clear_error_not_a_crash() {
        let base = serve_with(1, |base| {
            let rel = serde_json::json!([{"tag_name": "v1", "draft": false, "assets": [{"name": "a.zip", "browser_download_url": format!("{base}/a.zip")}]}]);
            vec![("/releases".into(), rel.to_string().into_bytes())]
        });
        let e = fetch_from_releases(&format!("{}/releases", base)).unwrap_err().to_string();
        assert!(e.contains("None of this project's releases"), "{e}");
        assert!(fetch_from_releases("http://127.0.0.1:1/none").is_err());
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
