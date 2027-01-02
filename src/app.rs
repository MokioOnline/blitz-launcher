//! The launcher engine: settings, instances, run state, Mojang/loader metadata.

use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;
use std::process::Child;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::auth::AuthInner;
use crate::http;
use crate::util::{self, Error, Result};

pub const MANIFEST_URL: &str = "https://piston-meta.mojang.com/mc/game/version_manifest_v2.json";
pub const RESOURCES_URL: &str = "https://resources.download.minecraft.net";
pub const ADOPTIUM_URL: &str = "https://api.adoptium.net";
pub const FABRIC_URL: &str = "https://meta.fabricmc.net/v2";
pub const QUILT_URL: &str = "https://meta.quiltmc.org/v3";

pub fn now_ms() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

/* ------------------------------------------------------------------ */
/* Settings and instances                                              */
/* ------------------------------------------------------------------ */

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    #[serde(rename = "javaPath")]
    pub java_path: String,
    #[serde(rename = "defaultMemoryMB")]
    pub default_memory_mb: i64,
    #[serde(rename = "jvmArgs", skip_serializing_if = "String::is_empty")]
    pub jvm_args: String,
    #[serde(skip_serializing_if = "util::is_zero")]
    pub width: i64,
    #[serde(skip_serializing_if = "util::is_zero")]
    pub height: i64,
    #[serde(skip_serializing_if = "util::is_false")]
    pub fullscreen: bool,
    #[serde(rename = "consoleOnLaunch", skip_serializing_if = "util::is_false")]
    pub console_on_launch: bool,
    /// The same for the Blitz Client (its own switch: the Launcher's and the Client's settings are never shared).
    #[serde(rename = "clientConsoleOnLaunch", skip_serializing_if = "util::is_false")]
    pub client_console_on_launch: bool,
    /// Download new Blitz releases from GitHub by itself.
    #[serde(rename = "autoUpdate", skip_serializing_if = "util::is_true")]
    pub auto_update: bool,
    /// Show the Developer menu (projects, live updates, restart and rejoin).
    #[serde(rename = "developer", skip_serializing_if = "util::is_false")]
    pub developer: bool,
    /// Keep several Minecraft accounts and switch between them from the top-right menu.
    #[serde(rename = "multiAccount", skip_serializing_if = "util::is_false")]
    pub multi_account: bool,
    /// Start Blitz and the Blitz Client when the computer starts (a login item that runs `--play-client`).
    #[serde(rename = "autoPlayClient", skip_serializing_if = "util::is_false")]
    pub auto_play_client: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            java_path: String::new(),
            default_memory_mb: 0, // 0: no limit
            jvm_args: String::new(),
            width: 0,
            height: 0,
            fullscreen: false,
            console_on_launch: false,
            client_console_on_launch: false,
            auto_update: true,
            developer: false,
            multi_account: false,
            auto_play_client: false,
        }
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Instance {
    pub id: String,
    pub name: String,
    pub mc: String,
    #[serde(rename = "mcType")]
    pub mc_type: String,
    pub loader: String, // vanilla | fabric | quilt | forge | neoforge | stevenarella
    #[serde(rename = "loaderVersion")]
    pub loader_version: String,
    /// Turn off the automatic mod updates that run when the game starts (on for everyone who never touched it).
    #[serde(rename = "autoUpdateOff", skip_serializing_if = "util::is_false")]
    pub auto_update_off: bool,
    /// The logo shown on the instance: `block`, `blitz` or `custom` (then `icon.png` is in its folder).
    #[serde(skip_serializing_if = "String::is_empty")]
    pub icon: String,
    /// Stevenarella only: server to join on launch.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub server: String,
    #[serde(rename = "memoryMB")]
    pub memory_mb: i64,
    #[serde(rename = "jvmArgs", skip_serializing_if = "String::is_empty")]
    pub jvm_args: String,
    #[serde(skip_serializing_if = "util::is_zero")]
    pub width: i64,
    #[serde(skip_serializing_if = "util::is_zero")]
    pub height: i64,
    #[serde(skip_serializing_if = "util::is_false")]
    pub fullscreen: bool,
    pub created: i64,
    #[serde(rename = "lastPlayed")]
    pub last_played: i64,
    /// Set on instances that belong to a Developer-menu project (they are kept out of the Library).
    #[serde(rename = "devProject", skip_serializing_if = "String::is_empty")]
    pub dev_project: String,
}

#[derive(Clone, Debug, Default)]
pub struct Status {
    pub state: String, // idle | installing | running
    pub phase: String,
    pub done: usize,
    pub total: usize,
    pub err: String,
}

#[derive(Clone, Debug)]
pub struct InstView {
    pub inst: Instance,
    pub status: Status,
    /// The game files are installed on this computer (Play is only offered then).
    pub installed: bool,
}

/* ------------------------------------------------------------------ */
/* Run: the live state of one instance                                 */
/* ------------------------------------------------------------------ */

pub struct RunInner {
    pub state: String,
    pub phase: String,
    pub done: usize,
    pub total: usize,
    pub err: String,
    pub logs: Vec<String>,
    pub base: usize,
    pub stopped: bool,
}

pub struct Run {
    pub inner: Mutex<RunInner>,
    pub child: Mutex<Option<Child>>,
    /// Game arguments for the next start only (for example to rejoin a world), cleared once used.
    pub extra_args: Mutex<Vec<String>>,
}

impl Run {
    pub fn new() -> Run {
        Run {
            inner: Mutex::new(RunInner {
                state: "idle".into(),
                phase: String::new(),
                done: 0,
                total: 0,
                err: String::new(),
                logs: Vec::new(),
                base: 0,
                stopped: false,
            }),
            child: Mutex::new(None),
            extra_args: Mutex::new(Vec::new()),
        }
    }

    /// The one-shot extra game arguments, emptying them.
    pub fn take_extra_args(&self) -> Vec<String> {
        std::mem::take(&mut *self.extra_args.lock().unwrap())
    }

    pub fn status(&self) -> Status {
        let r = self.inner.lock().unwrap();
        Status { state: r.state.clone(), phase: r.phase.clone(), done: r.done, total: r.total, err: r.err.clone() }
    }

    pub fn set_phase(&self, phase: &str, total: usize) {
        let mut r = self.inner.lock().unwrap();
        r.phase = phase.to_string();
        r.done = 0;
        r.total = total;
    }

    pub fn tick(&self) {
        self.inner.lock().unwrap().done += 1;
    }

    pub fn log_line(&self, s: &str) {
        let mut r = self.inner.lock().unwrap();
        r.logs.push(s.trim_end_matches(|c: char| c == '\r' || c == '\n').to_string());
        if r.logs.len() > 5000 {
            r.logs.drain(..1000);
            r.base += 1000;
        }
    }

    pub fn logs_from(&self, from: usize) -> (Vec<String>, usize) {
        let r = self.inner.lock().unwrap();
        let end = r.base + r.logs.len();
        let from = from.max(r.base).min(end);
        (r.logs[from - r.base..].to_vec(), end)
    }

    pub fn fail(&self, err: &Error) {
        self.log_line(&format!("[launcher] Error: {}", err));
        let mut r = self.inner.lock().unwrap();
        r.state = "idle".into();
        r.phase = String::new();
        r.err = err.to_string();
    }
}

/* ------------------------------------------------------------------ */
/* App                                                                 */
/* ------------------------------------------------------------------ */

#[derive(Clone, Debug, Deserialize, Default)]
#[serde(default)]
pub struct ManifestEntry {
    pub id: String,
    #[serde(rename = "type")]
    pub kind: String,
    pub url: String,
    pub sha1: String,
}

#[derive(Clone, Debug, Deserialize, Default)]
#[serde(default)]
pub struct Manifest {
    pub versions: Vec<ManifestEntry>,
}

#[derive(Clone, Debug)]
pub struct LoaderVer {
    pub id: String,
    pub label: String,
    pub stable: bool,
    pub recommended: bool,
}

pub struct App {
    pub root: PathBuf,
    pub shared: PathBuf,
    pub instances: PathBuf,
    pub settings: Mutex<Settings>,
    pub runs: Mutex<HashMap<String, Arc<Run>>>,
    manifest: Mutex<Option<(Arc<Manifest>, Instant)>>,
    games_cache: Mutex<HashMap<String, (Instant, Vec<String>)>>,
    lv_cache: Mutex<HashMap<String, (Instant, Vec<LoaderVer>)>>,
    pub idx_cache: Mutex<HashMap<String, (Instant, Vec<crate::forge::Entry>)>>,
    pub auth: Mutex<AuthInner>,
    pub refresh_lock: Mutex<()>,
    pub mod_lock: Mutex<()>,
    /// Developer menu: projects and their live-update state.
    pub dev: crate::devtools::Hub,
}

pub const CACHE_TTL: Duration = Duration::from_secs(600);

impl App {
    pub fn new(root: PathBuf) -> Arc<App> {
        let shared = root.join("shared");
        let instances = root.join("instances");
        let _ = fs::create_dir_all(&shared);
        let _ = fs::create_dir_all(&instances);
        let mut set = Settings::default();
        if let Ok(b) = fs::read(root.join("settings.json")) {
            if let Ok(s) = serde_json::from_slice::<Settings>(&b) {
                set = s;
            }
        }
        set.default_memory_mb = util::clamp_memory(set.default_memory_mb);
        let acct = crate::auth::read_account(&root);
        let auth = AuthInner::new(acct, crate::auth::read_saved(&root));
        let root_for_dev = root.clone();
        Arc::new(App {
            root,
            shared,
            instances,
            settings: Mutex::new(set),
            runs: Mutex::new(HashMap::new()),
            manifest: Mutex::new(None),
            games_cache: Mutex::new(HashMap::new()),
            lv_cache: Mutex::new(HashMap::new()),
            idx_cache: Mutex::new(HashMap::new()),
            auth: Mutex::new(auth),
            refresh_lock: Mutex::new(()),
            mod_lock: Mutex::new(()),
            dev: crate::devtools::Hub::new(&root_for_dev),
        })
    }

    pub fn settings(&self) -> Settings {
        self.settings.lock().unwrap().clone()
    }

    pub fn save_settings(&self, s: Settings) -> Result<()> {
        *self.settings.lock().unwrap() = s.clone();
        let b = serde_json::to_vec_pretty(&s)?;
        fs::write(self.root.join("settings.json"), b)?;
        Ok(())
    }

    /// Validate and store new launcher-wide settings.
    pub fn update_settings(&self, mut req: Settings) -> Result<Settings> {
        req.java_path = req.java_path.trim().to_string();
        if !req.java_path.is_empty() {
            let p = PathBuf::from(&req.java_path);
            if !p.is_file() {
                return Err(Error::new(format!(
                    "No file found at \"{}\". Leave the Java path empty to use the automatic one.",
                    req.java_path
                )));
            }
        }
        req.default_memory_mb = util::clamp_memory(req.default_memory_mb);
        req.jvm_args = req.jvm_args.trim().to_string();
        if req.jvm_args.len() > 1000 || req.jvm_args.contains(|c: char| c == '\0' || c == '\r' || c == '\n') {
            return Err(Error::new("Java options must be one line, up to 1000 characters."));
        }
        if (req.width != 0 || req.height != 0)
            && (req.width < 320 || req.width > 16384 || req.height < 240 || req.height > 16384)
        {
            return Err(Error::new("Window size must be at least 320×240 (leave both empty for the game's default)."));
        }
        if req.auto_play_client != self.settings().auto_play_client {
            crate::autostart::set(req.auto_play_client)?;
        }
        self.save_settings(req.clone())?;
        Ok(req)
    }

    pub fn run_for(&self, id: &str) -> Arc<Run> {
        let mut m = self.runs.lock().unwrap();
        m.entry(id.to_string()).or_insert_with(|| Arc::new(Run::new())).clone()
    }

    pub fn game_active(&self) -> bool {
        let runs: Vec<Arc<Run>> = self.runs.lock().unwrap().values().cloned().collect();
        runs.iter().any(|r| r.status().state != "idle")
    }

    pub fn inst_dir(&self, id: &str) -> PathBuf {
        self.instances.join(id)
    }
    pub fn game_dir(&self, id: &str) -> PathBuf {
        self.inst_dir(id).join("game")
    }
    pub fn inst_file(&self, id: &str) -> PathBuf {
        self.inst_dir(id).join("instance.json")
    }

    pub fn load_instance(&self, id: &str) -> Result<Instance> {
        if !util::valid_id(id) {
            return Err(Error::new("bad id"));
        }
        let b = fs::read(self.inst_file(id)).map_err(|_| Error::new("instance not found"))?;
        Ok(serde_json::from_slice(&b)?)
    }

    pub fn save_instance(&self, inst: &Instance) -> Result<()> {
        fs::create_dir_all(self.game_dir(&inst.id))?;
        let b = serde_json::to_vec_pretty(inst)?;
        fs::write(self.inst_file(&inst.id), b)?;
        Ok(())
    }

    pub fn list_instances(&self) -> Vec<Instance> {
        let mut out = Vec::new();
        if let Ok(rd) = fs::read_dir(&self.instances) {
            for e in rd.flatten() {
                let name = e.file_name().to_string_lossy().to_string();
                if let Ok(i) = self.load_instance(&name) {
                    out.push(i);
                }
            }
        }
        let key = |i: &Instance| if i.last_played == 0 { i.created } else { i.last_played };
        out.sort_by(|a, b| key(b).cmp(&key(a)));
        out
    }

    pub fn inst_views(&self) -> Vec<InstView> {
        self.list_instances()
            .into_iter()
            // only accounts that own Bedrock see it
            .filter(|inst| !crate::bedrock::is_bedrock(&inst.loader) || self.shows_bedrock())
            .map(|inst| {
                let status = self.run_for(&inst.id).status();
                let installed = self.is_installed(&inst);
                InstView { inst, status, installed }
            })
            .collect()
    }

    /* ---------- Mojang and loader metadata ---------- */

    pub fn manifest(&self) -> Result<Arc<Manifest>> {
        {
            let g = self.manifest.lock().unwrap();
            if let Some((m, t)) = g.as_ref() {
                if t.elapsed() < CACHE_TTL {
                    return Ok(m.clone());
                }
            }
        }
        let m: Manifest = http::get_json(MANIFEST_URL)?;
        let m = Arc::new(m);
        *self.manifest.lock().unwrap() = Some((m.clone(), Instant::now()));
        Ok(m)
    }

    pub fn versions(&self) -> Result<Vec<(String, String)>> {
        let m = self
            .manifest()
            .map_err(|e| Error::new(format!("Could not reach Mojang's servers: {}", e)))?;
        Ok(m.versions.iter().map(|v| (v.id.clone(), v.kind.clone())).collect())
    }

    pub fn loader_base(&self, loader: &str) -> Option<&'static str> {
        match loader {
            "fabric" => Some(FABRIC_URL),
            "quilt" => Some(QUILT_URL),
            _ => None,
        }
    }

    /// Minecraft versions a loader supports. None means "every version" (vanilla).
    pub fn loader_games(&self, loader: &str) -> Result<Option<Vec<String>>> {
        if crate::forge::uses_installer(loader) {
            return Ok(Some(self.installer_games(loader)?));
        }
        if crate::rustclient::is_rust_client(loader) {
            return Ok(Some(crate::rustclient::games()));
        }
        let base = match self.loader_base(loader) {
            Some(b) => b,
            None => return Ok(None),
        };
        let key = format!("games-{}", loader);
        if let Some((t, v)) = self.games_cache.lock().unwrap().get(&key) {
            if t.elapsed() < CACHE_TTL {
                return Ok(Some(v.clone()));
            }
        }
        #[derive(Deserialize, Default)]
        #[serde(default)]
        struct G {
            version: String,
        }
        let raw: Vec<G> = http::get_json(&format!("{}/versions/game", base))?;
        let out: Vec<String> = raw.into_iter().map(|g| g.version).collect();
        self.games_cache.lock().unwrap().insert(key, (Instant::now(), out.clone()));
        Ok(Some(out))
    }

    pub fn loader_versions(&self, loader: &str, mc: &str) -> Result<Vec<LoaderVer>> {
        if crate::forge::uses_installer(loader) && !mc.is_empty() {
            return self.installer_versions(loader, mc);
        }
        if crate::rustclient::is_rust_client(loader) && !mc.is_empty() {
            return Ok(crate::rustclient::versions());
        }
        let base = self.loader_base(loader).ok_or_else(|| Error::new("unknown loader"))?;
        if mc.is_empty() {
            return Err(Error::new("unknown loader"));
        }
        let key = format!("lv-{}-{}", loader, mc);
        if let Some((t, v)) = self.lv_cache.lock().unwrap().get(&key) {
            if t.elapsed() < CACHE_TTL {
                return Ok(v.clone());
            }
        }
        #[derive(Deserialize, Default)]
        #[serde(default)]
        struct L {
            version: String,
            stable: Option<bool>,
        }
        #[derive(Deserialize, Default)]
        #[serde(default)]
        struct E {
            loader: L,
        }
        let raw: Vec<E> = http::get_json(&format!("{}/versions/loader/{}", base, util::url_encode(mc)))?;
        let mut out = Vec::new();
        let mut rec = false;
        for e in raw {
            let ver = e.loader.version;
            let lower = ver.to_lowercase();
            let mut stable = !lower.contains('-') && !lower.contains('+');
            if let Some(s) = e.loader.stable {
                stable = stable && s;
            }
            let mut item = LoaderVer { id: ver.clone(), label: ver, stable, recommended: false };
            if !stable {
                item.label.push_str(" (beta)");
            }
            if stable && !rec {
                item.recommended = true;
                rec = true;
            }
            out.push(item);
        }
        self.lv_cache.lock().unwrap().insert(key, (Instant::now(), out.clone()));
        Ok(out)
    }

    /* ---------- instance management ---------- */

    pub fn create_instance(
        self: &Arc<Self>,
        name: &str,
        mc: &str,
        loader: &str,
        loader_version: &str,
        memory_mb: i64,
    ) -> Result<Instance> {
        if crate::bedrock::is_bedrock(loader) {
            return self.create_bedrock_instance(name);
        }
        let loader = if loader.is_empty() { "vanilla" } else { loader };
        if loader != "vanilla" {
            if self.loader_base(loader).is_none()
                && !crate::forge::uses_installer(loader)
                && !crate::rustclient::is_rust_client(loader)
            {
                return Err(Error::new("That loader is not supported."));
            }
            if loader_version.is_empty() {
                return Err(Error::new("Pick a loader version."));
            }
        }
        let m = self.manifest().map_err(|e| Error::new(format!("Could not reach Mojang's servers: {}", e)))?;
        let mc_type = m
            .versions
            .iter()
            .find(|e| e.id == mc)
            .map(|e| e.kind.clone())
            .ok_or_else(|| Error::new("Unknown Minecraft version."))?;
        let mut name = name.trim().to_string();
        if name.is_empty() {
            name = format!("{} {}", crate::gui::dialogs::loader_name(loader), mc);
        }
        if name.chars().count() > 60 {
            name = name.chars().take(60).collect();
        }
        // a negative number means "use the default from Settings"; 0 is no limit
        let mem = if memory_mb < 0 { self.settings().default_memory_mb } else { util::clamp_memory(memory_mb) };
        let inst = Instance {
            id: format!("{}-{}", util::slug(&name), util::rand_hex(2)),
            name,
            mc: mc.to_string(),
            mc_type,
            loader: loader.to_string(),
            loader_version: loader_version.to_string(),
            memory_mb: mem,
            created: now_ms(),
            ..Default::default()
        };
        // new instances start with the logo chosen in Settings > Customize > Appearance
        let mut inst = inst;
        let look = crate::appearance::Appearance::load(&self.root);
        inst.icon = crate::appearance::ICON_BLOCK.into();
        if look.icon == crate::appearance::ICON_BLITZ {
            inst.icon = crate::appearance::ICON_BLITZ.into();
        }
        self.save_instance(&inst)?;
        if look.icon == crate::appearance::ICON_CUSTOM {
            let src = crate::appearance::custom_icon_path(&self.root);
            if fs::copy(&src, self.inst_dir(&inst.id).join("icon.png")).is_ok() {
                inst.icon = crate::appearance::ICON_CUSTOM.into();
                self.save_instance(&inst)?;
            }
        }
        let _ = self.start_job(&inst.id, false); // download everything in the background
        Ok(inst)
    }

    pub fn delete_instance(&self, id: &str) -> Result<()> {
        if !util::valid_id(id) {
            return Err(Error::new("bad id"));
        }
        if self.run_for(id).status().state != "idle" {
            return Err(Error::new("Wait for the instance to finish (or stop it) before deleting."));
        }
        fs::remove_dir_all(self.inst_dir(id))?;
        self.runs.lock().unwrap().remove(id);
        Ok(())
    }

    pub fn update_instance(
        &self,
        id: &str,
        name: &str,
        memory_mb: i64,
        jvm_args: &str,
        width: i64,
        height: i64,
        fullscreen: bool,
    ) -> Result<Instance> {
        let mut inst = self.load_instance(id)?;
        if self.run_for(id).status().state != "idle" {
            return Err(Error::new("Stop the game before changing its options."));
        }
        let name = name.trim();
        if name.is_empty() || name.chars().count() > 60 {
            return Err(Error::new("Give the instance a name (up to 60 characters)."));
        }
        let memory_mb = util::clamp_memory(memory_mb);
        let args = jvm_args.trim();
        if args.len() > 1000 || args.contains(|c: char| c == '\0' || c == '\r' || c == '\n') {
            return Err(Error::new("Java options must be one line, up to 1000 characters."));
        }
        if (width != 0 || height != 0) && (width < 320 || width > 16384 || height < 240 || height > 16384) {
            return Err(Error::new("Window size must be at least 320×240 (leave both empty for the default)."));
        }
        inst.name = name.to_string();
        inst.memory_mb = memory_mb;
        inst.jvm_args = args.to_string();
        inst.width = width;
        inst.height = height;
        inst.fullscreen = fullscreen;
        self.save_instance(&inst)?;
        Ok(inst)
    }

    pub fn duplicate_instance(&self, id: &str) -> Result<Instance> {
        let inst = self.load_instance(id)?;
        crate::bedrock::refuse_files(&inst)?;
        if self.run_for(id).status().state != "idle" {
            return Err(Error::new("Stop the game before duplicating it."));
        }
        let mut name = format!("{} copy", inst.name);
        if name.chars().count() > 60 {
            name = name.chars().take(60).collect();
        }
        let mut cp = inst.clone();
        cp.id = format!("{}-{}", util::slug(&name), util::rand_hex(2));
        cp.name = name;
        cp.created = now_ms();
        cp.last_played = 0;
        if let Err(e) = util::copy_tree(&self.inst_dir(id), &self.inst_dir(&cp.id)) {
            let _ = fs::remove_dir_all(self.inst_dir(&cp.id));
            return Err(Error::new(format!("Could not copy the instance: {}", e)));
        }
        if let Err(e) = self.save_instance(&cp) {
            let _ = fs::remove_dir_all(self.inst_dir(&cp.id));
            return Err(e);
        }
        Ok(cp)
    }

    pub fn open_game_folder(&self, id: &str) -> Result<()> {
        self.load_instance(id)?;
        util::open_folder(&self.game_dir(id));
        Ok(())
    }

    /* ---------- removing everything ---------- */

    fn data_root_ok(&self) -> bool {
        match self.root.file_name() {
            Some(n) => n == "BlitzLauncher" && self.root.parent().is_some(),
            None => false,
        }
    }

    /// Delete every file Blitz saved. With `remove_app` it also deletes the program itself.
    pub fn erase_all(&self, remove_app: bool) -> Result<()> {
        if !self.data_root_ok() {
            return Err(Error::new(format!("refusing to delete {:?}: not a Blitz data folder", self.root)));
        }
        if self.game_active() {
            return Err(Error::new("Close the game (and wait for any download to finish) first."));
        }
        if let Some(parent) = self.root.parent() {
            let _ = fs::remove_dir_all(parent.join("CubbyLauncher")); // data from before the rename
        }
        // never leave Blitz starting with the computer after its data is gone
        let _ = crate::autostart::set(false);
        let _ = fs::remove_dir_all(&self.root);
        if remove_app {
            if let Ok(exe) = std::env::current_exe() {
                let _ = fs::remove_file(exe);
            }
        }
        let _ = fs::remove_dir_all(&self.root);
        Ok(())
    }
}

#[cfg(test)]
mod settings_tests {
    use super::*;

    #[test]
    fn the_launcher_and_the_client_have_separate_game_log_settings() {
        let root = std::env::temp_dir().join(format!("blitz-settings-sep-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let app = App::new(root.clone());
        let fresh = app.settings();
        assert!(!fresh.console_on_launch && !fresh.client_console_on_launch, "both are off by default");
        assert!(!fresh.auto_play_client, "starting with the device is off by default");
        // turning one on leaves the other alone, and both survive a restart
        let mut req = fresh.clone();
        req.console_on_launch = true;
        app.update_settings(req).unwrap();
        let s = app.settings();
        assert!(s.console_on_launch && !s.client_console_on_launch);
        let mut req = s.clone();
        req.console_on_launch = false;
        req.client_console_on_launch = true;
        app.update_settings(req).unwrap();
        let again = App::new(root.clone()).settings();
        assert!(!again.console_on_launch && again.client_console_on_launch);
        let _ = fs::remove_dir_all(&root);
    }
}
