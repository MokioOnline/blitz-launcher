//! Minecraft: Bedrock Edition.
//!
//! Blitz never downloads or unpacks the game itself.
//!
//! * Windows installs "Minecraft for Windows" from the Microsoft Store (through `winget`).
//! * Linux has no official Bedrock. Blitz installs the community `mcpelauncher` from Flathub, which
//!   runs the Android version and downloads it from the player's own Google Play purchase.
//!
//! No mods or packs can be added through Blitz.

use std::io::{BufRead, BufReader, Read};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::thread::sleep;
use std::time::{Duration, Instant};

use serde::Deserialize;

use crate::app::{now_ms, App, Instance, Run};
use crate::auth::{self, MC};
use crate::util::{self, Error, Result};

pub const LOADER: &str = "bedrock";

/// "Minecraft for Windows" in the Microsoft Store.
const STORE_ID: &str = "9NBLGGH2JHXJ";
const PACKAGE: &str = "Microsoft.MinecraftUWP";
const PROCESS: &str = "Minecraft.Windows.exe";

/// mcpelauncher on Flathub.
const FLATPAK_APP: &str = "io.mrarm.mcpelauncher";
const FLATHUB: &str = "https://dl.flathub.org/repo/flathub.flatpakrepo";

pub fn is_bedrock(loader: &str) -> bool {
    loader == LOADER
}

pub fn supported() -> bool {
    cfg!(any(windows, all(target_os = "linux", any(target_arch = "x86_64", target_arch = "aarch64"))))
}

/// For everything that would put files into an instance (or carry them out of it).
pub fn refuse_files(inst: &Instance) -> Result<()> {
    if is_bedrock(&inst.loader) {
        return Err(Error::new("Bedrock Edition doesn't take mods or packs through Blitz."));
    }
    Ok(())
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Item {
    name: String,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Entitlements {
    items: Vec<Item>,
}

fn lists_bedrock(body: &[u8]) -> bool {
    let e: Entitlements = serde_json::from_slice(body).unwrap_or_default();
    e.items.iter().any(|i| i.name == "game_minecraft_bedrock" || i.name == "product_minecraft_bedrock")
}

/// The installed check runs PowerShell, and the Library asks every few seconds: remember the answer.
static INSTALLED: Mutex<Option<(Instant, bool)>> = Mutex::new(None);

/// The last ownership answer: (account, owns it if the check worked, when).
static OWNED: Mutex<Option<(String, Option<bool>, Instant)>> = Mutex::new(None);

fn remember(uuid: &str, owns: Option<bool>) {
    *OWNED.lock().unwrap() = Some((uuid.to_string(), owns, Instant::now()));
}

/// A "yes" or "no" stands for this account; a failed check is tried again after a minute.
fn recall(uuid: &str) -> Option<bool> {
    match OWNED.lock().unwrap().as_ref() {
        Some((u, Some(v), _)) if u == uuid => Some(*v),
        Some((u, None, t)) if u == uuid && t.elapsed() < Duration::from_secs(60) => Some(false),
        _ => None,
    }
}

fn command(program: &str) -> Command {
    let mut c = Command::new(program);
    c.stdin(Stdio::null());
    crate::launch::hide_window(&mut c);
    c
}

fn output_contains(program: &str, args: &[&str], needle: &str) -> bool {
    command(program)
        .args(args)
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).contains(needle))
        .unwrap_or(false)
}

fn query_installed() -> bool {
    if !cfg!(windows) {
        return command("flatpak").args(["info", FLATPAK_APP]).output().map(|o| o.status.success()).unwrap_or(false);
    }
    let script = format!("if (Get-AppxPackage -Name {}) {{ 'blitz-yes' }}", PACKAGE);
    output_contains("powershell", &["-NoProfile", "-NonInteractive", "-Command", &script], "blitz-yes")
}

pub fn installed() -> bool {
    if !supported() {
        return false;
    }
    let mut g = INSTALLED.lock().unwrap();
    if let Some((t, v)) = *g {
        if t.elapsed() < Duration::from_secs(30) {
            return v;
        }
    }
    let v = query_installed();
    *g = Some((Instant::now(), v));
    v
}

fn forget_installed() {
    *INSTALLED.lock().unwrap() = None;
}

fn running() -> bool {
    if !cfg!(windows) {
        return output_contains("flatpak", &["ps", "--columns=application"], FLATPAK_APP);
    }
    let filter = format!("IMAGENAME eq {}", PROCESS);
    output_contains("tasklist", &["/FI", &filter, "/NH"], PROCESS)
}

pub fn kill() {
    if !cfg!(windows) {
        let _ = command("flatpak").args(["kill", FLATPAK_APP]).output();
        return;
    }
    let _ = command("taskkill").args(["/IM", PROCESS, "/F"]).output();
}

/// Run an installer command, copying what it prints into the game log. True when it succeeded.
fn logged(run: &Arc<Run>, program: &str, args: &[&str]) -> bool {
    let child = command(program).args(args).stdout(Stdio::piped()).stderr(Stdio::null()).spawn();
    let mut child = match child {
        Ok(c) => c,
        Err(e) => {
            run.log_line(&format!("[launcher] {} is not available: {}", program, e));
            return false;
        }
    };
    if let Some(out) = child.stdout.take() {
        for line in BufReader::new(out).split(b'\n').map_while(|l| l.ok()) {
            let line = String::from_utf8_lossy(&line);
            // progress bars are redrawn with carriage returns: keep the last state
            let last = line.trim_end().rsplit('\r').next().unwrap_or("").trim();
            if !last.is_empty() {
                run.log_line(last);
            }
        }
    }
    child.wait().map(|s| s.success()).unwrap_or(false)
}

/// Let Windows download and install the game. If `winget` can't, open the game's Store page.
fn install_windows(run: &Arc<Run>) -> Result<()> {
    run.set_phase("Downloading from the Microsoft Store", 0);
    run.log_line("[launcher] Asking Windows to install Minecraft for Windows from the Microsoft Store.");
    let args = [
        "install", "--id", STORE_ID, "--source", "msstore", "--exact",
        "--accept-package-agreements", "--accept-source-agreements",
    ];
    logged(run, "winget", &args);
    forget_installed();
    // what matters is whether the game is there now, not winget's exit code
    if installed() {
        return Ok(());
    }
    let page = format!("ms-windows-store://pdp/?productid={}", STORE_ID);
    let _ = command("explorer").arg(page).spawn();
    Err(Error::new(
        "Windows couldn't install the game by itself. Its Microsoft Store page is opening: press Install or Get there (signed in with the account that owns Bedrock), then come back and press Install.",
    ))
}

/// Install mcpelauncher for this user only, so no administrator password is needed.
fn install_linux(run: &Arc<Run>) -> Result<()> {
    if !output_contains("flatpak", &["--version"], "Flatpak") {
        return Err(Error::new(
            "Bedrock on Linux needs Flatpak. Install \"flatpak\" with your system's software manager, then press Install again.",
        ));
    }
    run.set_phase("Downloading the Bedrock runtime", 0);
    run.log_line("[launcher] Installing mcpelauncher from Flathub.");
    let ok = logged(run, "flatpak", &["remote-add", "--user", "--if-not-exists", "flathub", FLATHUB])
        && logged(run, "flatpak", &["install", "--user", "--noninteractive", "-y", "flathub", FLATPAK_APP]);
    forget_installed();
    if ok && installed() {
        return Ok(());
    }
    Err(Error::new("Could not install mcpelauncher from Flathub. The game log says why."))
}

/// Start the game. On Linux the returned process is `flatpak run`, and what it prints goes to the game log.
fn start(run: &Arc<Run>) -> Result<Option<Child>> {
    if cfg!(windows) {
        // explorer's exit code means nothing for protocol links
        command("explorer").arg("minecraft:").spawn()?.wait()?;
        return Ok(None);
    }
    let mut child = command("flatpak").args(["run", FLATPAK_APP]).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn()?;
    if let Some(out) = child.stdout.take() {
        copy_to_log(out, run.clone());
    }
    if let Some(err) = child.stderr.take() {
        copy_to_log(err, run.clone());
    }
    Ok(Some(child))
}

fn copy_to_log(from: impl Read + Send + 'static, run: Arc<Run>) {
    std::thread::spawn(move || {
        for line in BufReader::new(from).split(b'\n').map_while(|l| l.ok()) {
            run.log_line(&String::from_utf8_lossy(&line));
        }
    });
}

impl App {
    /// Does the signed-in Minecraft account own Bedrock Edition?
    pub fn owns_bedrock(&self) -> Result<bool> {
        let acct = self.fresh_account()?;
        let bearer = format!("Bearer {}", acct.mc_token);
        let r = auth::send(
            "GET",
            &format!("{}/entitlements/mcstore", MC),
            &[("Authorization", bearer.as_str()), ("Accept", "application/json")],
            None,
        )?;
        if r.status != 200 {
            return Err(Error::new(format!("Could not check which editions you own (Mojang answered HTTP {}).", r.status)));
        }
        let owns = lists_bedrock(&r.body);
        remember(&acct.uuid, Some(owns));
        Ok(owns)
    }

    /// Whether the Library should show a Bedrock instance to the signed-in account.
    pub fn shows_bedrock(&self) -> bool {
        let Some(acct) = self.account() else { return false };
        if !supported() {
            return false;
        }
        recall(&acct.uuid).unwrap_or_else(|| {
            self.owns_bedrock().unwrap_or_else(|_| {
                remember(&acct.uuid, None);
                false
            })
        })
    }

    fn require_bedrock(&self) -> Result<()> {
        if !supported() {
            return Err(Error::new("Bedrock Edition can only be played on Windows and Linux."));
        }
        if !self.owns_bedrock()? {
            return Err(Error::new("This account doesn't own Minecraft: Bedrock Edition."));
        }
        Ok(())
    }

    /// There is one Bedrock game per computer user (with one set of worlds), so one instance at most.
    pub fn create_bedrock_instance(self: &Arc<Self>, name: &str) -> Result<Instance> {
        self.require_bedrock()?;
        if self.list_instances().iter().any(|i| is_bedrock(&i.loader)) {
            return Err(Error::new("Bedrock Edition is already in your Library."));
        }
        let mut name: String = name.trim().chars().take(60).collect();
        if name.is_empty() {
            name = "Minecraft Bedrock".into();
        }
        let inst = Instance {
            id: format!("{}-{}", util::slug(&name), util::rand_hex(2)),
            name,
            mc: "Latest".into(),
            mc_type: LOADER.into(),
            loader: LOADER.into(),
            icon: crate::appearance::ICON_BLOCK.into(),
            created: now_ms(),
            ..Default::default()
        };
        self.save_instance(&inst)?;
        let _ = self.start_job(&inst.id, false); // download in the background
        Ok(inst)
    }

    /// The background work behind Install and Play for a Bedrock instance.
    pub fn run_bedrock_job(self: &Arc<Self>, inst: &Instance, run: &Arc<Run>, play: bool) {
        if let Err(e) = self.bedrock_job(inst, run, play) {
            run.fail(&e);
            return;
        }
        let mut r = run.inner.lock().unwrap();
        r.state = "idle".into();
        r.phase = String::new();
    }

    /// Returns when the install is done or, with `play`, when the game has closed.
    fn bedrock_job(&self, inst: &Instance, run: &Arc<Run>, play: bool) -> Result<()> {
        run.set_phase("Checking your licence", 0);
        self.require_bedrock()?;
        if !installed() {
            if cfg!(windows) {
                install_windows(run)?;
            } else {
                install_linux(run)?;
            }
        }
        if !play {
            run.log_line("[launcher] Ready to play.");
            return Ok(());
        }
        run.set_phase("Starting", 0);
        // Blitz may have been reopened while the game was still up
        let mut child = if running() { None } else { start(run)? };
        let started = Instant::now();
        while !running() {
            if let Some(Ok(Some(status))) = child.as_mut().map(|c| c.try_wait()) {
                if !status.success() {
                    return Err(Error::new("Minecraft closed while starting. The game log says why."));
                }
            }
            if started.elapsed() > Duration::from_secs(90) {
                return Err(Error::new("Minecraft didn't start. Open it once from your system's app menu to see what it says."));
            }
            sleep(Duration::from_secs(1));
        }
        {
            let mut r = run.inner.lock().unwrap();
            r.state = "running".into();
            r.phase = String::new();
            r.stopped = false;
        }
        let mut played = inst.clone();
        played.last_played = now_ms();
        let _ = self.save_instance(&played);
        run.log_line("[launcher] Minecraft is running.");
        if !cfg!(windows) {
            run.log_line("[launcher] First time: sign in with the Google account that bought Minecraft, then press Play there.");
        }
        while running() {
            sleep(Duration::from_secs(2));
        }
        if let Some(mut c) = child {
            let _ = c.wait(); // collect the finished process
        }
        run.log_line("[launcher] Minecraft closed.");
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_bedrock_entitlement_counts() {
        assert!(lists_bedrock(br#"{"items":[{"name":"game_minecraft"},{"name":"game_minecraft_bedrock"}]}"#));
        assert!(lists_bedrock(br#"{"items":[{"name":"product_minecraft_bedrock"}]}"#));
        assert!(!lists_bedrock(br#"{"items":[{"name":"game_minecraft"},{"name":"product_minecraft"}]}"#));
        assert!(!lists_bedrock(b"{}"));
        assert!(!lists_bedrock(b"not json"));
    }

    #[test]
    fn a_bedrock_instance_takes_no_files() {
        let root = std::env::temp_dir().join(format!("blitz-bedrock-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let app = App::new(root.clone());
        let inst = Instance { id: "bed".into(), name: "Bedrock".into(), mc: "Latest".into(), loader: LOADER.into(), ..Default::default() };
        app.save_instance(&inst).unwrap();
        let jar = root.join("a.jar");
        std::fs::write(&jar, b"x").unwrap();
        assert!(app.add_mod_file("bed", &jar).is_err());
        assert!(app.add_rpack_file("bed", &jar).is_err());
        assert!(app.install_mod("bed", "abc").is_err());
        assert!(app.install_rpack("bed", "abc").is_err());
        assert!(app.duplicate_instance("bed").is_err());
        assert!(app.export_instance("bed", &root.join("out.zip"), false).is_err());
        let _ = std::fs::remove_dir_all(&root);
    }
}
