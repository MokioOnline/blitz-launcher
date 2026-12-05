//! Blitz Client: the in-game Fabric mod (`blitz-client/` in the repository), set up and started
//! from the launcher's client mode.
//!
//! Pressing Play there makes (once) a normal Fabric instance called "Blitz Client", makes sure
//! Fabric API and the client mod are in it, writes the person's client settings next to it, and
//! starts it through the usual launch path. The mod reads `config/blitzclient.json`; switching a
//! module in the in-game menu writes the same file, and `pull` brings those changes back here.
//!
//! The mod jar is a release asset of this repository (`blitz-client.jar` plus a `.sha256`), built
//! by the release workflow. For development, a `blitz-client.jar` placed in the Blitz data folder
//! is used instead.

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use sha2::{Digest, Sha256};

use crate::app::{App, Instance, Run};
use crate::http;
use crate::util::{Error, Result};

/// Name of the instance the launcher keeps for the client.
pub const NAME: &str = "Blitz Client";
/// The Minecraft version the bundled mod is built for.
pub const MC: &str = "26.1";
/// Fabric API on Modrinth; the mod needs it.
pub const FABRIC_API: &str = "P7dR8mSH";
pub const JAR: &str = "blitz-client.jar";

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

impl App {
    pub fn client_instance(&self) -> Option<Instance> {
        self.list_instances().into_iter().find(is_client_instance)
    }

    /// The settings file the mod reads, and the copy of what the launcher last wrote there.
    fn client_paths(&self, id: &str) -> (PathBuf, PathBuf) {
        let dir = self.game_dir(id).join("config");
        (dir.join("blitzclient.json"), dir.join(".blitzclient.sent.json"))
    }

    /// The mod jar's bytes: a development copy in the data folder, or the checked release download.
    fn client_jar(&self) -> Result<Vec<u8>> {
        let dev = self.root.join(JAR);
        if dev.is_file() {
            let b = fs::read(&dev)?;
            if looks_like_jar(&b) {
                return Ok(b);
            }
            return Err(Error::new(format!("{} in the Blitz folder is not a valid jar file.", JAR)));
        }
        let (url, sum_url) = jar_urls().ok_or_else(|| Error::new("This build of Blitz does not know where to download the client from."))?;
        let missing = |e: Error| {
            Error::new(format!(
                "Could not download Blitz Client ({}). It is published with each release of Blitz; if this is a fresh repository, \
                 push a version tag so the release workflow builds it, or put a built {} in the Blitz folder.",
                e, JAR
            ))
        };
        let sum_text = http::get_limited(&sum_url, 4096).map_err(missing)?;
        let want = String::from_utf8_lossy(&sum_text)
            .split_whitespace()
            .next()
            .map(|s| s.to_lowercase())
            .filter(|s| s.len() == 64 && s.chars().all(|c| c.is_ascii_hexdigit()))
            .ok_or_else(|| Error::new("The Blitz Client checksum file is not valid."))?;
        let bytes = http::get_limited(&url, 32 * 1024 * 1024).map_err(missing)?;
        let got = hex(&Sha256::digest(&bytes));
        if got != want {
            return Err(Error::new("The downloaded Blitz Client did not match its checksum, so it was not installed."));
        }
        if !looks_like_jar(&bytes) {
            return Err(Error::new("The downloaded Blitz Client is not a valid jar file."));
        }
        Ok(bytes)
    }

    /// Fabric API, the client jar and the settings file, all in place for the next launch.
    fn ensure_client_files(&self, id: &str, cfg_json: &str, run: &Run) -> Result<()> {
        // Fabric API
        let has_api = self.list_mods(id).map(|m| m.iter().any(|e| e.project_id == FABRIC_API)).unwrap_or(false);
        if !has_api {
            run.set_phase("Installing Fabric API", 0);
            self.install_mod(id, FABRIC_API)?;
        }

        // the client jar: replaced when the launcher changes version, or when a development copy differs
        let mods = self.mods_dir(id);
        fs::create_dir_all(&mods)?;
        let dest = mods.join(JAR);
        let marker = self.inst_dir(id).join("blitz-client.version");
        let dev = self.root.join(JAR).is_file();
        let current = fs::read_to_string(&marker).map(|s| s.trim() == crate::updater::VERSION).unwrap_or(false);
        if dev || !dest.is_file() || !current {
            run.set_phase("Getting Blitz Client", 0);
            let bytes = self.client_jar()?;
            let tmp = mods.join(format!("{}.part", JAR));
            fs::write(&tmp, &bytes)?;
            fs::rename(&tmp, &dest)?;
            fs::write(&marker, crate::updater::VERSION)?;
        }

        // the settings
        let (cfg, sent) = self.client_paths(id);
        if let Some(dir) = cfg.parent() {
            fs::create_dir_all(dir)?;
        }
        fs::write(&cfg, cfg_json)?;
        fs::write(&sent, cfg_json)?;
        Ok(())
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
        {
            let mut r = run.inner.lock().unwrap();
            r.state = "installing".into();
            r.phase = "Setting up Blitz Client".into();
            r.err = String::new();
            r.done = 0;
            r.total = 0;
        }
        run.log_line("[launcher] Setting up Blitz Client");
        if let Err(e) = self.ensure_client_files(&inst.id, cfg_json, &run) {
            run.fail(&e);
            return Err(e);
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
}
