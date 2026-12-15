//! Developer tools: projects (mods, resource packs, data packs), each with its own game, live
//! updates when files are saved, and a one-click restart that drops you back where you were.
//!
//! How a change reaches a running game:
//! * **Mods**: a save triggers the project's build. The new jar is compared with the one the game
//!   started from; classes whose code changed are hot-swapped into the running JVM through a
//!   debug agent that only listens on this computer (see `jdwp`). Java allows that for edits
//!   inside method bodies. Anything bigger (new methods or classes, resources inside the jar) is
//!   noticed and reported as "restart needed".
//! * **Resource and data packs**: a save mirrors the files into the game; the game is told to
//!   reload with F3+T (resources) or /reload (data).
//! * **Restart and rejoin**: stops the game, rebuilds, and starts it straight into the same world
//!   or server (`session`), for everything live updates cannot do.

pub mod jars;
pub mod jdwp;
pub mod live;
pub mod runner;
pub mod session;
pub mod watch;

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::app::{now_ms, App, Instance};
use crate::util::{self, Error, Result};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    #[default]
    Mod,
    Resources,
    Data,
}

impl Kind {
    pub const ALL: [Kind; 3] = [Kind::Mod, Kind::Resources, Kind::Data];
    pub fn label(self) -> &'static str {
        match self {
            Kind::Mod => "Mod",
            Kind::Resources => "Resource pack",
            Kind::Data => "Data pack",
        }
    }
    pub fn hint(self) -> &'static str {
        match self {
            Kind::Mod => "Fabric, Quilt, Forge or NeoForge. Saved code changes are built and applied to the running game.",
            Kind::Resources => "A resource pack folder (with pack.mcmeta). Saved files are copied into the game.",
            Kind::Data => "A data pack folder (with pack.mcmeta). Saved files are copied into a world.",
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Project {
    pub id: String,
    pub name: String,
    pub kind: Kind,
    /// The project's folder.
    pub path: String,
    /// The game this project runs in (see `Instance::dev_project`).
    pub instance_id: String,
    /// Mods: run a command to build (usually Gradle). Off for a ready-made jar.
    pub build: bool,
    /// Empty means the usual Gradle command.
    pub build_cmd: String,
    /// Where the finished jar ends up; `*` may be used in the file name. Empty means `build/libs/*.jar`.
    pub jar_glob: String,
    /// Files and folders to watch (relative to the project). Empty means a sensible default.
    pub watch: Vec<String>,
    /// Apply changes when files are saved.
    pub auto: bool,
    /// Data packs: the world folder to put the pack in (empty = the one opened last).
    pub world: String,
    pub created: i64,
}

impl Default for Project {
    fn default() -> Self {
        Project {
            id: String::new(),
            name: String::new(),
            kind: Kind::Mod,
            path: String::new(),
            instance_id: String::new(),
            build: true,
            build_cmd: String::new(),
            jar_glob: String::new(),
            watch: Vec::new(),
            auto: true,
            world: String::new(),
            created: 0,
        }
    }
}

impl Project {
    pub fn dir(&self) -> PathBuf {
        PathBuf::from(&self.path)
    }
    pub fn slug(&self) -> String {
        let s = util::slug(&self.name);
        if s.is_empty() {
            self.id.clone()
        } else {
            s
        }
    }
    pub fn build_cmd_eff(&self) -> String {
        if self.build_cmd.trim().is_empty() {
            runner::default_build_cmd().to_string()
        } else {
            self.build_cmd.trim().to_string()
        }
    }
    pub fn jar_glob_eff(&self) -> String {
        if self.jar_glob.trim().is_empty() {
            "build/libs/*.jar".to_string()
        } else {
            self.jar_glob.trim().to_string()
        }
    }
    /// What to watch for saves.
    pub fn watch_eff(&self) -> Vec<String> {
        if !self.watch.is_empty() {
            return self.watch.clone();
        }
        match self.kind {
            Kind::Resources | Kind::Data => vec![".".into()],
            Kind::Mod => {
                if self.build {
                    ["src", "build.gradle", "build.gradle.kts", "gradle.properties", "settings.gradle", "settings.gradle.kts"].iter().map(|s| s.to_string()).collect()
                } else {
                    // a ready-made jar: watch the folder it lands in
                    let g = self.jar_glob_eff();
                    let parent = Path::new(&g).parent().map(|p| p.to_string_lossy().to_string()).filter(|p| !p.is_empty()).unwrap_or_else(|| ".".into());
                    vec![parent]
                }
            }
        }
    }
}

/* ------------------------------------------------------------------ */
/* Live state                                                          */
/* ------------------------------------------------------------------ */

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Phase {
    #[default]
    Idle,
    Building,
    Applying,
}

#[derive(Default)]
struct Rt {
    phase: Phase,
    message: String,
    ok: bool,
    restart: Vec<String>,
    log: Vec<String>,
    applied: u64,
    port: u16,
    running: bool,
    baseline: jars::Index,
    snap: watch::TreeSnap,
    snap_init: bool,
    dirty_since: Option<Instant>,
}

/// What the interface shows for a project.
#[derive(Clone, Debug, Default)]
pub struct RtView {
    pub phase: Phase,
    pub message: String,
    pub ok: bool,
    /// Why the game has to be restarted to get the latest changes (empty = nothing pending).
    pub restart: Vec<String>,
    pub log: Vec<String>,
    /// How many updates have been applied live so far.
    pub applied: u64,
}

pub struct Hub {
    file: PathBuf,
    projects: Mutex<Vec<Project>>,
    rts: Mutex<HashMap<String, Rt>>,
    watcher: AtomicBool,
}

impl Hub {
    pub fn new(root: &Path) -> Hub {
        let file = root.join("dev_projects.json");
        let projects = fs::read(&file).ok().and_then(|b| serde_json::from_slice::<Vec<Project>>(&b).ok()).unwrap_or_default();
        Hub { file, projects: Mutex::new(projects), rts: Mutex::new(HashMap::new()), watcher: AtomicBool::new(false) }
    }

    pub fn list(&self) -> Vec<Project> {
        self.projects.lock().unwrap().clone()
    }

    pub fn get(&self, id: &str) -> Option<Project> {
        self.projects.lock().unwrap().iter().find(|p| p.id == id).cloned()
    }

    fn write(&self, list: &[Project]) -> Result<()> {
        let tmp = self.file.with_extension("json.tmp");
        fs::write(&tmp, serde_json::to_vec_pretty(list)?)?;
        fs::rename(&tmp, &self.file)?;
        Ok(())
    }

    pub fn upsert(&self, p: Project) -> Result<()> {
        let mut g = self.projects.lock().unwrap();
        match g.iter_mut().find(|x| x.id == p.id) {
            Some(x) => *x = p,
            None => g.push(p),
        }
        self.write(&g)
    }

    pub fn remove(&self, id: &str) -> Result<()> {
        let mut g = self.projects.lock().unwrap();
        g.retain(|p| p.id != id);
        self.rts.lock().unwrap().remove(id);
        self.write(&g)
    }

    fn rt<R>(&self, id: &str, f: impl FnOnce(&mut Rt) -> R) -> R {
        let mut g = self.rts.lock().unwrap();
        f(g.entry(id.to_string()).or_default())
    }

    fn log(&self, id: &str, line: &str) {
        let line: String = line.trim_end().chars().take(400).collect();
        self.rt(id, |r| {
            r.log.push(line);
            if r.log.len() > 600 {
                let cut = r.log.len() - 500;
                r.log.drain(..cut);
            }
        });
    }

    fn say(&self, id: &str, ok: bool, msg: impl Into<String>) {
        let msg = msg.into();
        self.log(id, &format!("— {}", msg));
        self.rt(id, |r| {
            r.ok = ok;
            r.message = msg;
        });
    }

    pub fn view(&self, id: &str) -> RtView {
        self.rt(id, |r| RtView {
            phase: r.phase,
            message: r.message.clone(),
            ok: r.ok,
            restart: r.restart.clone(),
            log: r.log.iter().rev().take(200).rev().cloned().collect(),
            applied: r.applied,
        })
    }
}

/// The debug-agent option for this launch, replacing any left from the last one.
pub fn with_debug_arg(existing: &str, port: u16) -> String {
    let mut v: Vec<&str> = existing.split_whitespace().filter(|t| !t.starts_with("-agentlib:jdwp")).collect();
    let agent = format!("-agentlib:jdwp=transport=dt_socket,server=y,suspend=n,address=127.0.0.1:{}", port);
    v.push(&agent);
    v.join(" ")
}

/// The same options without the debug agent.
pub fn without_debug_arg(existing: &str) -> String {
    existing.split_whitespace().filter(|t| !t.starts_with("-agentlib:jdwp")).collect::<Vec<_>>().join(" ")
}

fn free_port() -> Result<u16> {
    let l = std::net::TcpListener::bind("127.0.0.1:0").map_err(|e| Error::new(format!("no free port for the debugger: {}", e)))?;
    Ok(l.local_addr()?.port())
}

/* ------------------------------------------------------------------ */
/* Actions                                                             */
/* ------------------------------------------------------------------ */

impl App {
    pub fn dev_add(&self, name: &str, kind: Kind, path: &str) -> Result<Project> {
        let name: String = name.trim().chars().take(60).collect();
        if name.is_empty() {
            return Err(Error::new("Give the project a name."));
        }
        let dir = PathBuf::from(path.trim());
        if !dir.is_dir() {
            return Err(Error::new("That folder does not exist."));
        }
        let id = format!("{}-{}", util::slug(&name), util::rand_hex(2));
        let p = Project { id: id.clone(), name, kind, path: dir.to_string_lossy().to_string(), created: now_ms(), ..Default::default() };
        if matches!(kind, Kind::Resources | Kind::Data) && !dir.join("pack.mcmeta").is_file() {
            self.dev.log(&id, "Warning: this folder has no pack.mcmeta, so Minecraft will not recognise it as a pack.");
        }
        self.dev.upsert(p.clone())?;
        Ok(p)
    }

    pub fn dev_save_project(&self, p: Project) -> Result<()> {
        if self.dev.get(&p.id).is_none() {
            return Err(Error::new("Unknown project."));
        }
        if !p.dir().is_dir() {
            return Err(Error::new("That folder does not exist."));
        }
        self.dev.upsert(p)
    }

    /// Remove a project, and optionally its game too.
    pub fn dev_remove(&self, id: &str, delete_game: bool) -> Result<()> {
        let p = self.dev.get(id).ok_or_else(|| Error::new("Unknown project."))?;
        if !p.instance_id.is_empty() {
            if self.run_for(&p.instance_id).status().state != "idle" {
                return Err(Error::new("Close the game before removing the project."));
            }
            if delete_game {
                let _ = self.delete_instance(&p.instance_id);
            } else if let Ok(mut inst) = self.load_instance(&p.instance_id) {
                // a game that stays becomes an ordinary one again, back in the Library, without the debug agent
                inst.dev_project = String::new();
                inst.jvm_args = without_debug_arg(&inst.jvm_args);
                let _ = self.save_instance(&inst);
            }
        }
        self.dev.remove(id)
    }

    /// Make `inst_id` this project's game (called after the game was created from the dialog).
    pub fn dev_attach_instance(&self, pid: &str, inst_id: &str) -> Result<()> {
        let mut p = self.dev.get(pid).ok_or_else(|| Error::new("Unknown project."))?;
        let mut inst = self.load_instance(inst_id)?;
        inst.dev_project = pid.to_string();
        self.save_instance(&inst)?;
        let old = std::mem::replace(&mut p.instance_id, inst_id.to_string());
        self.dev.upsert(p)?;
        // choosing another version replaces the previous game (unless it is in use)
        if !old.is_empty() && old != inst_id && self.run_for(&old).status().state == "idle" {
            let _ = self.delete_instance(&old);
        }
        Ok(())
    }

    fn dev_instance(&self, p: &Project) -> Result<Instance> {
        if p.instance_id.is_empty() {
            return Err(Error::new("Choose a Minecraft version and loader for this project first."));
        }
        self.load_instance(&p.instance_id).map_err(|_| Error::new("This project's game no longer exists. Choose a version and loader again."))
    }

    /// Run the project's build command.
    fn dev_build(&self, p: &Project) -> Result<()> {
        self.dev.rt(&p.id, |r| {
            r.phase = Phase::Building;
            r.message = "Building…".into();
        });
        self.dev.log(&p.id, &format!("$ {}", p.build_cmd_eff()));
        let ok = runner::run(&p.dir(), &p.build_cmd_eff(), Duration::from_secs(20 * 60), |l| self.dev.log(&p.id, l));
        match ok {
            Ok(true) => Ok(()),
            Ok(false) => Err(Error::new("The build failed. The output below shows why.")),
            Err(e) => Err(e),
        }
    }

    /// Put the project's current files into the game (build first, for mods).
    fn dev_deploy(&self, p: &Project, inst: &Instance) -> Result<()> {
        let res = self.dev_deploy_inner(p, inst);
        self.dev.rt(&p.id, |r| r.phase = Phase::Idle);
        res
    }

    fn dev_deploy_inner(&self, p: &Project, inst: &Instance) -> Result<()> {
        let gd = self.game_dir(&inst.id);
        match p.kind {
            Kind::Mod => {
                if p.build {
                    self.dev_build(p)?;
                }
                let jar = jars::find_jar(&p.dir(), &p.jar_glob_eff()).ok_or_else(|| Error::new(format!("No jar found at \"{}\" after the build. Set where the finished jar ends up in the project settings.", p.jar_glob_eff())))?;
                let idx = jars::index(&jar)?;
                let mods = self.mods_dir(&inst.id);
                fs::create_dir_all(&mods)?;
                fs::copy(&jar, mods.join(format!("{}-dev.jar", p.slug())))?;
                self.dev.rt(&p.id, |r| r.baseline = idx);
            }
            Kind::Resources => {
                let dst = gd.join("resourcepacks").join(p.slug());
                runner::mirror(&p.dir(), &dst)?;
                crate::packs::enable_in_options(&gd, &p.slug(), &inst.mc)?;
            }
            Kind::Data => {
                let world = if p.world.trim().is_empty() { session::newest_world(&gd) } else { Some(p.world.clone()) };
                let world = world.ok_or_else(|| Error::new("Open a world in this game once (or pick one in the project settings), then try again."))?;
                runner::mirror(&p.dir(), &gd.join("saves").join(world).join("datapacks").join(p.slug()))?;
            }
        }
        Ok(())
    }

    /// Start the project's game with the project's latest build.
    pub fn dev_launch(self: &Arc<Self>, pid: &str) -> Result<()> {
        let p = self.dev.get(pid).ok_or_else(|| Error::new("Unknown project."))?;
        let mut inst = self.dev_instance(&p)?;
        if self.run_for(&inst.id).status().state != "idle" {
            return Err(Error::new("This project's game is already starting or running."));
        }
        self.dev.rt(pid, |r| {
            r.restart.clear();
            r.port = 0;
            r.running = false;
        });
        if let Err(e) = self.dev_deploy(&p, &inst) {
            self.dev.rt(pid, |r| r.phase = Phase::Idle);
            self.dev.say(pid, false, e.to_string());
            return Err(e);
        }
        if p.kind == Kind::Mod {
            // a debug agent on this computer only, so saved code can be swapped into the running game
            let port = free_port()?;
            inst.jvm_args = with_debug_arg(&inst.jvm_args, port);
            self.save_instance(&inst)?;
            self.dev.rt(pid, |r| r.port = port);
        }
        let snap = watch::snapshot(&p.dir(), &p.watch_eff());
        self.dev.rt(pid, |r| {
            r.phase = Phase::Idle;
            r.snap = snap;
            r.snap_init = true;
            r.dirty_since = None;
            r.running = true;
        });
        self.dev.say(pid, true, "Starting the game…");
        self.dev_ensure_watcher();
        self.start_job(&inst.id, true)
    }

    /// Stop the game and wait for it to close.
    fn dev_stop_and_wait(&self, inst_id: &str) -> Result<()> {
        self.stop(inst_id);
        let t = Instant::now();
        while self.run_for(inst_id).status().state != "idle" {
            if t.elapsed() > Duration::from_secs(30) {
                return Err(Error::new("The game did not close."));
            }
            std::thread::sleep(Duration::from_millis(150));
        }
        Ok(())
    }

    /// Stop, rebuild and start again in the world or server the player was in.
    pub fn dev_restart(self: &Arc<Self>, pid: &str) -> Result<()> {
        let app = self.clone();
        let id = pid.to_string();
        self.restart_with(pid, &|iid| app.dev_stop_and_wait(iid), &|| app.dev_launch(&id))
    }

    /// `dev_restart` with the stop and start steps passed in, so the order of events can be tested.
    fn restart_with(&self, pid: &str, stop: &dyn Fn(&str) -> Result<()>, launch: &dyn Fn() -> Result<()>) -> Result<()> {
        let p = self.dev.get(pid).ok_or_else(|| Error::new("Unknown project."))?;
        let inst = self.dev_instance(&p)?;
        let run = self.run_for(&inst.id);
        // where the player is has to be read before the game closes
        let sess = if run.status().state == "running" { session::detect(&self.game_dir(&inst.id)) } else { session::Session::None };
        let args = session::quick_play_args(&inst.mc, &sess);
        self.dev.say(pid, true, "Restarting…");
        stop(&inst.id)?;
        if args.is_empty() {
            let why = match &sess {
                session::Session::World(_) | session::Session::Server(_) => format!("Minecraft {} cannot open {} from the command line, so it starts at the title screen.", inst.mc, sess.describe()),
                session::Session::None => "Starting again at the title screen.".to_string(),
            };
            self.dev.say(pid, true, why);
        } else {
            self.dev.say(pid, true, format!("Restarting and rejoining {}…", sess.describe()));
        }
        *run.extra_args.lock().unwrap() = args;
        let res = launch();
        if res.is_err() {
            run.extra_args.lock().unwrap().clear();
        }
        res
    }

    /// Rebuild now and apply the result (the "Build now" button).
    pub fn dev_build_now(self: &Arc<Self>, pid: &str) -> Result<()> {
        let p = self.dev.get(pid).ok_or_else(|| Error::new("Unknown project."))?;
        if self.dev.rt(pid, |r| r.phase) != Phase::Idle {
            return Err(Error::new("A build is already running."));
        }
        self.dev.rt(pid, |r| r.phase = Phase::Building);
        let app = self.clone();
        std::thread::spawn(move || app.dev_apply(&p));
        Ok(())
    }

    /// One round of "something was saved": build, then apply to the running game.
    fn dev_apply(&self, p: &Project) {
        let done = |app: &App| app.dev.rt(&p.id, |r| r.phase = Phase::Idle);
        let inst = match self.dev_instance(p) {
            Ok(i) => i,
            Err(e) => {
                self.dev.say(&p.id, false, e.to_string());
                done(self);
                return;
            }
        };
        match p.kind {
            Kind::Mod => {
                if p.build {
                    if let Err(e) = self.dev_build(p) {
                        self.dev.say(&p.id, false, e.to_string());
                        done(self);
                        return;
                    }
                }
                let Some(jar) = jars::find_jar(&p.dir(), &p.jar_glob_eff()) else {
                    self.dev.say(&p.id, false, format!("The build finished but no jar was found at \"{}\".", p.jar_glob_eff()));
                    done(self);
                    return;
                };
                let (port, running, base) = self.dev.rt(&p.id, |r| (r.port, r.running, r.baseline.clone()));
                if !running || port == 0 {
                    self.dev.say(&p.id, true, "Built. The game is not running; the next launch uses this build.");
                    done(self);
                    return;
                }
                self.dev.rt(&p.id, |r| r.phase = Phase::Applying);
                match live::apply_update(port, &jar, &base) {
                    Ok((o, next)) => {
                        let n = o.applied.len();
                        self.dev.rt(&p.id, |r| {
                            r.baseline = next;
                            r.restart = o.restart.clone();
                            r.applied += n as u64;
                        });
                        let msg = match (n, o.needs_restart()) {
                            (0, false) => "Built. No code changes to apply.".to_string(),
                            (n, false) => format!("Applied {} {} to the running game: {}.", n, if n == 1 { "class" } else { "classes" }, o.applied.join(", ")),
                            (0, true) => format!("Restart needed: {}.", o.restart.join("; ")),
                            (n, true) => format!("Applied {} live. Restart needed for the rest: {}.", n, o.restart.join("; ")),
                        };
                        self.dev.say(&p.id, !o.needs_restart(), msg);
                    }
                    Err(e) => self.dev.say(&p.id, false, format!("Could not apply the change: {}", e)),
                }
            }
            Kind::Resources | Kind::Data => match self.dev_deploy(p, &inst) {
                Ok(()) => {
                    let how = if p.kind == Kind::Resources { "press F3+T in the game to reload resources" } else { "run /reload in the game" };
                    self.dev.say(&p.id, true, format!("Files copied into the game: {}.", how));
                    self.dev.rt(&p.id, |r| r.applied += 1);
                }
                Err(e) => self.dev.say(&p.id, false, e.to_string()),
            },
        }
        done(self);
    }

    /// Started once: watches every project whose game is running.
    fn dev_ensure_watcher(self: &Arc<Self>) {
        if self.dev.watcher.swap(true, Ordering::SeqCst) {
            return;
        }
        let app = self.clone();
        std::thread::spawn(move || loop {
            std::thread::sleep(Duration::from_millis(600));
            app.dev_tick();
        });
    }

    pub fn dev_tick(self: &Arc<Self>) {
        for p in self.dev.list() {
            if p.instance_id.is_empty() {
                continue;
            }
            let running = self.run_for(&p.instance_id).status().state == "running";
            let fire = self.dev.rt(&p.id, |r| {
                if !running {
                    if r.running && r.phase == Phase::Idle {
                        r.running = false;
                        r.port = 0;
                        r.message = "The game closed.".into();
                    }
                    r.dirty_since = None;
                    return false;
                }
                r.running = true;
                if !p.auto || !r.snap_init {
                    return false;
                }
                let snap = watch::snapshot(&p.dir(), &p.watch_eff());
                if snap != r.snap {
                    r.snap = snap;
                    r.dirty_since = Some(Instant::now());
                }
                match r.dirty_since {
                    Some(t) if t.elapsed() >= Duration::from_millis(500) && r.phase == Phase::Idle => {
                        r.dirty_since = None;
                        r.phase = Phase::Building;
                        true
                    }
                    _ => false,
                }
            });
            if fire {
                let (app, p) = (self.clone(), p.clone());
                std::thread::spawn(move || app.dev_apply(&p));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::jars::make_jar;

    fn temp_root(tag: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!("blitz-dev-{}-{}-{}", tag, std::process::id(), now_ms()));
        let _ = fs::remove_dir_all(&p);
        fs::create_dir_all(&p).unwrap();
        p
    }

    fn app_with_game(root: &PathBuf, loader: &str, mc: &str) -> (Arc<App>, Project, Instance) {
        let app = App::new(root.clone());
        let proj_dir = root.join("proj");
        fs::create_dir_all(&proj_dir).unwrap();
        let p = app.dev_add("My Mod", Kind::Mod, proj_dir.to_str().unwrap()).unwrap();
        let inst = Instance { id: "dev-game".into(), name: "Dev: My Mod".into(), mc: mc.into(), loader: loader.into(), ..Default::default() };
        app.save_instance(&inst).unwrap();
        app.dev_attach_instance(&p.id, &inst.id).unwrap();
        let p = app.dev.get(&p.id).unwrap();
        let inst = app.load_instance("dev-game").unwrap();
        (app, p, inst)
    }

    #[test]
    fn projects_are_stored_and_survive_a_restart_of_the_launcher() {
        let root = temp_root("store");
        let app = App::new(root.clone());
        let a = root.join("a");
        let b = root.join("b");
        fs::create_dir_all(&a).unwrap();
        fs::create_dir_all(&b).unwrap();
        let p1 = app.dev_add("First", Kind::Mod, a.to_str().unwrap()).unwrap();
        let p2 = app.dev_add("Second", Kind::Resources, b.to_str().unwrap()).unwrap();
        assert_ne!(p1.id, p2.id);
        assert!(app.dev_add("", Kind::Mod, a.to_str().unwrap()).is_err(), "a name is needed");
        assert!(app.dev_add("Ghost", Kind::Mod, "/definitely/not/here").is_err(), "the folder must exist");
        // a second launcher on the same data folder sees them
        let again = Hub::new(&root);
        let names: Vec<_> = again.list().into_iter().map(|p| p.name).collect();
        assert_eq!(names, vec!["First", "Second"]);
        // as many as wanted
        for i in 0..20 {
            app.dev_add(&format!("P{i}"), Kind::Mod, a.to_str().unwrap()).unwrap();
        }
        assert_eq!(Hub::new(&root).list().len(), 22);
        app.dev_remove(&p1.id, false).unwrap();
        assert_eq!(Hub::new(&root).list().len(), 21);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn a_projects_game_is_hidden_and_tagged() {
        let root = temp_root("tag");
        let (app, p, inst) = app_with_game(&root, "fabric", "1.21.1");
        assert_eq!(inst.dev_project, p.id);
        assert_eq!(app.dev.get(&p.id).unwrap().instance_id, "dev-game");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn a_game_kept_after_removing_its_project_returns_to_the_library() {
        let root = temp_root("keep");
        let (app, p, inst) = app_with_game(&root, "fabric", "1.21.1");
        let mut i = inst.clone();
        i.jvm_args = with_debug_arg("-Xmx2G", 40000);
        app.save_instance(&i).unwrap();
        app.dev_remove(&p.id, false).unwrap();
        let back = app.load_instance("dev-game").unwrap();
        assert!(back.dev_project.is_empty(), "it must show in the Library again");
        assert_eq!(back.jvm_args, "-Xmx2G", "and no debug agent may stay behind");
        // while its game is running, the project cannot be removed from under it
        let (app, p, inst) = app_with_game(&temp_root("busy"), "fabric", "1.21.1");
        app.run_for(&inst.id).inner.lock().unwrap().state = "running".into();
        assert!(app.dev_remove(&p.id, true).is_err());
        assert!(app.dev.get(&p.id).is_some());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn the_debug_option_is_replaced_not_piled_up() {
        let a = with_debug_arg("-Xmx3G", 40000);
        assert_eq!(a, "-Xmx3G -agentlib:jdwp=transport=dt_socket,server=y,suspend=n,address=127.0.0.1:40000");
        let b = with_debug_arg(&a, 40001);
        assert_eq!(b.matches("jdwp").count(), 1);
        assert!(b.ends_with(":40001") && b.starts_with("-Xmx3G"));
        // and it only ever listens on this computer
        assert!(b.contains("address=127.0.0.1:"));
    }

    #[test]
    fn defaults_follow_the_kind_of_project() {
        let mut p = Project::default();
        assert!(p.auto && p.build);
        assert!(p.watch_eff().contains(&"src".to_string()));
        assert_eq!(p.jar_glob_eff(), "build/libs/*.jar");
        p.build = false;
        p.jar_glob = "out/jars/*.jar".into();
        assert_eq!(p.watch_eff(), vec!["out/jars"]);
        p.kind = Kind::Resources;
        assert_eq!(p.watch_eff(), vec!["."]);
        p.watch = vec!["custom".into()];
        assert_eq!(p.watch_eff(), vec!["custom"]);
    }

    #[test]
    fn launching_without_choosing_a_game_says_what_to_do() {
        let root = temp_root("nogame");
        let app = App::new(root.clone());
        let d = root.join("p");
        fs::create_dir_all(&d).unwrap();
        let p = app.dev_add("Lonely", Kind::Mod, d.to_str().unwrap()).unwrap();
        let e = app.dev_launch(&p.id).unwrap_err().to_string();
        assert!(e.contains("Choose a Minecraft version and loader"), "{e}");
        assert!(app.dev_launch("nope").is_err());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn deploying_a_prebuilt_mod_copies_it_into_the_game_and_remembers_what_it_contains() {
        let root = temp_root("deploy");
        let (app, mut p, inst) = app_with_game(&root, "fabric", "1.21.1");
        p.build = false;
        p.jar_glob = "libs/*.jar".into();
        app.dev_save_project(p.clone()).unwrap();
        fs::create_dir_all(p.dir().join("libs")).unwrap();
        make_jar(&p.dir().join("libs/my-mod-1.0.jar"), &[("a/B.class", b"1"), ("fabric.mod.json", b"{}")]);
        app.dev_deploy(&p, &inst).unwrap();
        assert!(app.mods_dir(&inst.id).join("my-mod-dev.jar").is_file());
        let (n_classes, n_res) = app.dev.rt(&p.id, |r| (r.baseline.classes.len(), r.baseline.resources.len()));
        assert_eq!((n_classes, n_res), (1, 1));
        // a missing jar is explained, not a crash
        fs::remove_file(p.dir().join("libs/my-mod-1.0.jar")).unwrap();
        let e = app.dev_deploy(&p, &inst).unwrap_err().to_string();
        assert!(e.contains("No jar found"), "{e}");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn a_resource_pack_project_is_mirrored_into_the_game_and_switched_on() {
        let root = temp_root("res");
        let app = App::new(root.clone());
        let d = root.join("pack");
        fs::create_dir_all(d.join("assets/minecraft/textures")).unwrap();
        fs::write(d.join("pack.mcmeta"), "{}").unwrap();
        fs::write(d.join("assets/minecraft/textures/a.png"), "1").unwrap();
        let p = app.dev_add("Cool Pack", Kind::Resources, d.to_str().unwrap()).unwrap();
        app.save_instance(&Instance { id: "g".into(), name: "g".into(), mc: "1.21.1".into(), loader: "vanilla".into(), ..Default::default() }).unwrap();
        app.dev_attach_instance(&p.id, "g").unwrap();
        let p = app.dev.get(&p.id).unwrap();
        let inst = app.load_instance("g").unwrap();
        app.dev_apply(&p);
        let gd = app.game_dir("g");
        assert!(gd.join("resourcepacks/cool-pack/assets/minecraft/textures/a.png").is_file());
        let opts = fs::read_to_string(gd.join("options.txt")).unwrap();
        assert!(opts.contains("file/cool-pack"), "{opts}");
        let v = app.dev.view(&p.id);
        assert!(v.ok && v.message.contains("F3+T"), "{}", v.message);
        // saving a texture copies it again
        fs::write(d.join("assets/minecraft/textures/a.png"), "22").unwrap();
        app.dev_deploy(&p, &inst).unwrap();
        assert_eq!(fs::read_to_string(gd.join("resourcepacks/cool-pack/assets/minecraft/textures/a.png")).unwrap(), "22");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn a_data_pack_needs_a_world_and_says_so() {
        let root = temp_root("data");
        let app = App::new(root.clone());
        let d = root.join("dp");
        fs::create_dir_all(d.join("data")).unwrap();
        fs::write(d.join("pack.mcmeta"), "{}").unwrap();
        fs::write(d.join("data/x.json"), "{}").unwrap();
        let p = app.dev_add("DP", Kind::Data, d.to_str().unwrap()).unwrap();
        app.save_instance(&Instance { id: "g".into(), name: "g".into(), mc: "1.21.1".into(), loader: "vanilla".into(), ..Default::default() }).unwrap();
        app.dev_attach_instance(&p.id, "g").unwrap();
        let p = app.dev.get(&p.id).unwrap();
        let inst = app.load_instance("g").unwrap();
        assert!(app.dev_deploy(&p, &inst).unwrap_err().to_string().contains("Open a world"));
        let w = app.game_dir("g").join("saves/Test World");
        fs::create_dir_all(&w).unwrap();
        fs::write(w.join("session.lock"), "1").unwrap();
        app.dev_deploy(&p, &inst).unwrap();
        assert!(w.join("datapacks/dp/data/x.json").is_file());
        let _ = fs::remove_dir_all(&root);
    }

    /// The order that makes "restart without losing your place" work: read where the player is,
    /// only then close the game, and hand the rejoin arguments to the next start.
    #[test]
    fn restart_reads_the_players_place_before_closing_and_rejoins_it() {
        let root = temp_root("rejoin");
        let (app, p, inst) = app_with_game(&root, "fabric", "26.1.2");
        let gd = app.game_dir(&inst.id);
        fs::create_dir_all(gd.join("logs")).unwrap();
        fs::create_dir_all(gd.join("saves/Survival")).unwrap();
        fs::write(gd.join("saves/Survival/session.lock"), "1").unwrap();
        fs::write(gd.join("logs/latest.log"), "[10:00:00] [Server thread/INFO]: Starting integrated minecraft server version 26.1.2\n").unwrap();
        // the game is "running"
        let run = app.run_for(&inst.id);
        run.inner.lock().unwrap().state = "running".into();

        let seen = std::sync::Mutex::new(Vec::<String>::new());
        let run2 = run.clone();
        let stop = |id: &str| -> Result<()> {
            seen.lock().unwrap().push(format!("stop:{id}"));
            // closing the game rewrites the log the way a real exit would; the answer must already be known
            fs::write(gd.join("logs/latest.log"), "[10:05:00] [Server thread/INFO]: Stopping server\n").unwrap();
            run2.inner.lock().unwrap().state = "idle".into();
            Ok(())
        };
        let run3 = run.clone();
        let launch = || -> Result<()> {
            seen.lock().unwrap().push(format!("launch:{}", run3.extra_args.lock().unwrap().join(" ")));
            Ok(())
        };
        app.restart_with(&p.id, &stop, &launch).unwrap();
        let seen = seen.lock().unwrap().clone();
        assert_eq!(seen, vec!["stop:dev-game".to_string(), "launch:--quickPlaySingleplayer Survival".to_string()]);
        assert!(app.dev.view(&p.id).message.contains("rejoining the world \"Survival\""), "{}", app.dev.view(&p.id).message);

        // on a version that cannot rejoin, the player is told instead of being surprised
        let mut old = app.load_instance(&inst.id).unwrap();
        old.mc = "1.12.2".into();
        app.save_instance(&old).unwrap();
        fs::write(gd.join("logs/latest.log"), "[10:00:00] [Server thread/INFO]: Starting integrated minecraft server version 1.12.2\n").unwrap();
        run.inner.lock().unwrap().state = "running".into();
        let stop2 = |_: &str| -> Result<()> {
            run.inner.lock().unwrap().state = "idle".into();
            Ok(())
        };
        app.restart_with(&p.id, &stop2, &|| Ok(())).unwrap();
        assert!(run.extra_args.lock().unwrap().is_empty());
        assert!(app.dev.view(&p.id).message.contains("cannot open"), "{}", app.dev.view(&p.id).message);
        // a failed relaunch does not leave stale arguments for some later start
        run.inner.lock().unwrap().state = "running".into();
        fs::write(gd.join("logs/latest.log"), "[10:00:00] [Render thread/INFO]: Connecting to a.b, 25565\n").unwrap();
        let mut newer = app.load_instance(&inst.id).unwrap();
        newer.mc = "26.1.2".into();
        app.save_instance(&newer).unwrap();
        let _ = app.restart_with(&p.id, &stop2, &|| Err(Error::new("boom")));
        assert!(run.extra_args.lock().unwrap().is_empty());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn the_watcher_applies_a_save_but_only_once_things_settle() {
        let root = temp_root("tick");
        let app = App::new(root.clone());
        let d = root.join("pk");
        fs::create_dir_all(&d).unwrap();
        fs::write(d.join("pack.mcmeta"), "{}").unwrap();
        fs::write(d.join("a.txt"), "1").unwrap();
        let p = app.dev_add("Tick", Kind::Resources, d.to_str().unwrap()).unwrap();
        app.save_instance(&Instance { id: "g".into(), name: "g".into(), mc: "1.21.1".into(), loader: "vanilla".into(), ..Default::default() }).unwrap();
        app.dev_attach_instance(&p.id, "g").unwrap();
        let run = app.run_for("g");
        run.inner.lock().unwrap().state = "running".into();
        // as the launch does: remember the files as they are now
        app.dev.rt(&p.id, |r| {
            r.snap = watch::snapshot(&d, &["."].map(String::from));
            r.snap_init = true;
        });
        app.dev_tick();
        assert_eq!(app.dev.view(&p.id).applied, 0, "nothing was saved");
        fs::write(d.join("a.txt"), "changed").unwrap();
        app.dev_tick(); // notices
        assert_eq!(app.dev.view(&p.id).applied, 0, "waits for the saving to settle");
        std::thread::sleep(Duration::from_millis(650));
        app.dev_tick(); // fires
        let t = Instant::now();
        while app.dev.view(&p.id).applied == 0 && t.elapsed() < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(50));
        }
        assert_eq!(app.dev.view(&p.id).applied, 1);
        assert!(app.game_dir("g").join("resourcepacks/tick/a.txt").is_file());
        // when the game closes, the project says so
        run.inner.lock().unwrap().state = "idle".into();
        app.dev_tick();
        assert!(app.dev.view(&p.id).message.contains("closed"));
        let _ = fs::remove_dir_all(&root);
    }

    fn have(tool: &str) -> bool {
        ["-version", "--version"].iter().any(|flag| {
            std::process::Command::new(tool).arg(flag).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).status().map(|s| s.success()).unwrap_or(false)
        })
    }

    /// The whole loop with only Minecraft replaced by a tiny program: real source files, a real
    /// build command (javac + jar), a real JVM running the result under the debug agent, then the
    /// source is edited and the watcher does the rest.
    #[test]
    #[cfg(unix)]
    fn saving_a_source_file_changes_the_running_program_end_to_end() {
        if !(have("javac") && have("java") && have("jar")) {
            eprintln!("skipped: needs a JDK");
            return;
        }
        let root = temp_root("e2e");
        let (app, mut p, inst) = app_with_game(&root, "fabric", "26.1.2");
        let src = p.dir().join("src");
        fs::create_dir_all(&src).unwrap();
        let main = "public class Main { public static void main(String[] a) throws Exception { for (int i = 0; i < 600; i++) { System.out.println(\"OUT:\" + Greeter.hello()); System.out.flush(); Thread.sleep(50); } } }";
        let greeter = |v: &str| format!("public class Greeter {{ public static String hello() {{ return \"{}\"; }} }}", v);
        fs::write(src.join("Main.java"), main).unwrap();
        fs::write(src.join("Greeter.java"), greeter("first")).unwrap();
        p.build_cmd = "rm -rf build && mkdir -p build/classes build/libs && javac -d build/classes src/*.java && jar cf build/libs/mymod.jar -C build/classes .".into();
        app.dev_save_project(p.clone()).unwrap();

        // "launch": build, deploy, and start the program from the deployed jar with the debug agent
        app.dev_deploy(&p, &inst).unwrap();
        let deployed = app.mods_dir(&inst.id).join("my-mod-dev.jar");
        assert!(deployed.is_file(), "the built jar must be deployed into the game");
        let port = free_port().unwrap();
        let mut child = std::process::Command::new("java")
            .arg(with_debug_arg("", port))
            .arg("-cp")
            .arg(&deployed)
            .arg("Main")
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null())
            .spawn()
            .unwrap();
        let out = child.stdout.take().unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            use std::io::BufRead;
            for l in std::io::BufReader::new(out).lines().map_while(|l| l.ok()) {
                if tx.send(l).is_err() {
                    return;
                }
            }
        });
        let wait_for = |want: &str| {
            let t = Instant::now();
            while t.elapsed() < Duration::from_secs(20) {
                if let Ok(l) = rx.recv_timeout(Duration::from_millis(200)) {
                    if l.trim() == want {
                        return true;
                    }
                }
            }
            false
        };
        struct Kill(std::process::Child);
        impl Drop for Kill {
            fn drop(&mut self) {
                let _ = self.0.kill();
                let _ = self.0.wait();
            }
        }
        let _guard = Kill(child);
        assert!(wait_for("OUT:first"), "the program never started");

        // what dev_launch does once the game is up
        app.run_for(&inst.id).inner.lock().unwrap().state = "running".into();
        let snap = watch::snapshot(&p.dir(), &p.watch_eff());
        app.dev.rt(&p.id, |r| {
            r.port = port;
            r.running = true;
            r.snap = snap;
            r.snap_init = true;
        });

        // the developer edits a method body and saves
        std::thread::sleep(Duration::from_millis(30));
        fs::write(src.join("Greeter.java"), greeter("second")).unwrap();
        let t = Instant::now();
        let mut last = String::new();
        while t.elapsed() < Duration::from_secs(40) {
            app.dev_tick();
            let v = app.dev.view(&p.id);
            let now = format!("{:?} | {} | {} log lines", v.phase, v.message, v.log.len());
            if now != last {
                eprintln!("[{:>5.1}s] {}", t.elapsed().as_secs_f32(), now);
                last = now;
            }
            if v.applied >= 1 {
                break;
            }
            std::thread::sleep(Duration::from_millis(300));
        }
        let v = app.dev.view(&p.id);
        assert_eq!(v.applied, 1, "nothing was applied: {} / {:?}", v.message, v.log);
        assert!(v.message.contains("Applied 1 class") && v.message.contains("Greeter"), "{}", v.message);
        assert!(v.restart.is_empty(), "a body edit needs no restart: {:?}", v.restart);
        assert!(wait_for("OUT:second"), "the running program did not change after the save");

        // now an edit a running game cannot take: a new method
        std::thread::sleep(Duration::from_millis(30));
        fs::write(src.join("Greeter.java"), "public class Greeter { public static String hello() { return \"third\"; } public static int extra() { return 1; } }").unwrap();
        let t = Instant::now();
        while t.elapsed() < Duration::from_secs(40) {
            app.dev_tick();
            if !app.dev.view(&p.id).restart.is_empty() {
                break;
            }
            std::thread::sleep(Duration::from_millis(300));
        }
        let v = app.dev.view(&p.id);
        assert!(v.restart.iter().any(|r| r.contains("a method was added")), "{:?} / {}", v.restart, v.message);
        assert!(v.message.contains("Restart needed"), "{}", v.message);
        assert!(wait_for("OUT:second"), "the game keeps running the last good code while a restart is pending");

        // a broken edit reports the compiler's complaint and leaves the game alone
        std::thread::sleep(Duration::from_millis(30));
        fs::write(src.join("Greeter.java"), "public class Greeter { this is not java }").unwrap();
        let t = Instant::now();
        let mut failed = false;
        while t.elapsed() < Duration::from_secs(40) {
            app.dev_tick();
            let v = app.dev.view(&p.id);
            if !v.ok && v.message.contains("build failed") {
                failed = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(300));
        }
        assert!(failed, "a failing build must be reported: {}", app.dev.view(&p.id).message);
        let log = app.dev.view(&p.id).log.join("\n");
        assert!(log.contains("error"), "the compiler output should be shown:\n{log}");
        assert!(wait_for("OUT:second"));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn the_developer_switch_is_saved_and_off_by_default() {
        let off = serde_json::to_string(&crate::app::Settings::default()).unwrap();
        assert!(!off.contains("developer"), "off is the default and is not written: {off}");
        let s = crate::app::Settings { developer: true, ..Default::default() };
        let json = serde_json::to_string(&s).unwrap();
        assert!(json.contains("\"developer\":true"), "{json}");
        let back: crate::app::Settings = serde_json::from_str(&json).unwrap();
        assert!(back.developer);
        // an old settings file without the field still loads, with the menu off
        let old: crate::app::Settings = serde_json::from_str("{}").unwrap();
        assert!(!old.developer);
    }

    #[test]
    fn project_games_never_appear_in_the_library_list() {
        let root = temp_root("lib");
        let (app, p, _inst) = app_with_game(&root, "forge", "1.20.1");
        app.save_instance(&Instance { id: "normal".into(), name: "Normal".into(), mc: "1.21.1".into(), loader: "vanilla".into(), ..Default::default() }).unwrap();
        let h = crate::gui::state::Handle::new(app.clone(), eframe::egui::Context::default());
        h.refresh();
        let snap = h.snapshot();
        let library: Vec<_> = snap.instances.iter().map(|v| v.inst.id.as_str()).collect();
        assert_eq!(library, vec!["normal"], "only ordinary games belong in the Library");
        assert_eq!(snap.dev.len(), 1);
        assert_eq!(snap.dev[0].inst.dev_project, p.id);
        // the Developer menu can still reach the game (any loader works: it is just an instance)
        assert_eq!(snap.dev[0].inst.loader, "forge");
        let _ = fs::remove_dir_all(&root);
    }
}
