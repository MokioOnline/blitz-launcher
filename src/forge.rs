//! Forge and NeoForge: version lists (read from their Maven metadata) and installation.
//!
//! Unlike Fabric and Quilt, these two ship no ready-made launcher profile. Each release has an
//! installer jar that downloads the libraries, patches the game and writes a normal
//! `versions/<id>/<id>.json` profile. We run that installer headless against the shared game
//! folder and then launch the resulting profile like any other.

use std::collections::HashSet;
use std::fs;
use std::io::{BufRead, BufReader};
use std::process::{Command, Stdio};
use std::time::Instant;

use serde::Deserialize;

use crate::app::{App, LoaderVer, Run};
use crate::http;
use crate::util::{Error, Result};

pub const FORGE_MAVEN: &str = "https://maven.minecraftforge.net/net/minecraftforge/forge";
pub const FORGE_PROMOS: &str = "https://files.minecraftforge.net/net/minecraftforge/forge/promotions_slim.json";
pub const NEOFORGE_MAVEN: &str = "https://maven.neoforged.net/releases/net/neoforged/neoforge";

/// Oldest Minecraft version offered for Forge (older installers do not support a headless install).
const FORGE_MIN_MC: [u32; 3] = [1, 7, 10];

/// Loaders that are installed by running an installer jar.
pub fn uses_installer(loader: &str) -> bool {
    loader == "forge" || loader == "neoforge"
}

/// One installable release.
#[derive(Clone, Debug)]
pub struct Entry {
    pub mc: String,
    /// What is stored in the instance as its loader version.
    pub id: String,
    pub beta: bool,
}

/* ------------------------------------------------------------------ */
/* Parsing                                                             */
/* ------------------------------------------------------------------ */

/// Every `<version>` inside the `<versions>` block of a maven-metadata.xml, oldest first.
fn xml_versions(xml: &str) -> Vec<String> {
    let body = match (xml.find("<versions>"), xml.find("</versions>")) {
        (Some(a), Some(b)) if b > a => &xml[a..b],
        _ => xml,
    };
    let mut out = Vec::new();
    let mut rest = body;
    while let Some(i) = rest.find("<version>") {
        let after = &rest[i + 9..];
        match after.find("</version>") {
            Some(j) => {
                out.push(after[..j].trim().to_string());
                rest = &after[j + 10..];
            }
            None => break,
        }
    }
    out
}

/// `1.21.1` -> [1, 21, 1]. None when the string is not plain dotted numbers.
fn mc_parts(mc: &str) -> Option<Vec<u32>> {
    let mut v = Vec::new();
    for p in mc.split('.') {
        v.push(p.parse::<u32>().ok()?);
    }
    if v.is_empty() {
        None
    } else {
        Some(v)
    }
}

fn mc_at_least(mc: &str, min: [u32; 3]) -> bool {
    match mc_parts(mc) {
        Some(mut p) => {
            while p.len() < 3 {
                p.push(0);
            }
            p[..3] >= min[..]
        }
        None => false,
    }
}

/// `1.20.1-47.3.0` -> ("1.20.1", "47.3.0"); `1.7.10-10.13.4.1614-1.7.10` -> ("1.7.10", "10.13.4.1614-1.7.10").
pub fn parse_forge(v: &str) -> Option<(String, String)> {
    let i = v.find('-')?;
    let (mc, rest) = (&v[..i], &v[i + 1..]);
    if rest.is_empty() || mc_parts(mc).is_none() {
        return None;
    }
    Some((mc.to_string(), rest.to_string()))
}

/// NeoForge numbers releases after the Minecraft version they are for:
/// `21.1.172` is Minecraft 1.21.1, `21.0.5` is 1.21, `20.4.237` is 1.20.4,
/// and from 2026 `26.1.0.10-beta` is 26.1 (`26.1.2.x` is 26.1.2).
pub fn neoforge_mc(v: &str) -> Option<String> {
    let core = v.split('-').next()?;
    let p: Vec<&str> = core.split('.').collect();
    if p.len() < 3 || p.iter().any(|s| s.parse::<u32>().is_err()) {
        return None;
    }
    let major: u32 = p[0].parse().ok()?;
    if major == 0 {
        return None; // the old "0.x" snapshot builds
    }
    if major >= 26 {
        // year-based Minecraft versions: 26.1 / 26.1.1 ...
        return Some(if p[2] == "0" { format!("{}.{}", p[0], p[1]) } else { format!("{}.{}.{}", p[0], p[1], p[2]) });
    }
    Some(if p[1] == "0" { format!("1.{}", p[0]) } else { format!("1.{}.{}", p[0], p[1]) })
}

/// Full Maven version of a Forge release (what its installer is filed under).
fn forge_full(mc: &str, id: &str) -> String {
    format!("{}-{}", mc, id)
}

fn installer_url(loader: &str, mc: &str, id: &str) -> String {
    if loader == "neoforge" {
        format!("{b}/{v}/neoforge-{v}-installer.jar", b = NEOFORGE_MAVEN, v = id)
    } else {
        let full = forge_full(mc, id);
        format!("{b}/{v}/forge-{v}-installer.jar", b = FORGE_MAVEN, v = full)
    }
}

/* ------------------------------------------------------------------ */
/* Version lists                                                       */
/* ------------------------------------------------------------------ */

fn get_text(url: &str) -> Result<String> {
    let b = http::get_bytes(url)?;
    Ok(String::from_utf8_lossy(&b).to_string())
}

impl App {
    /// All releases of Forge or NeoForge, newest first. Cached for ten minutes.
    fn installer_index(&self, loader: &str) -> Result<Vec<Entry>> {
        let key = format!("idx-{}", loader);
        if let Some((t, v)) = self.idx_cache.lock().unwrap().get(&key) {
            if t.elapsed() < crate::app::CACHE_TTL {
                return Ok(v.clone());
            }
        }
        let mut out: Vec<Entry> = Vec::new();
        if loader == "neoforge" {
            let xml = get_text(&format!("{}/maven-metadata.xml", NEOFORGE_MAVEN))
                .map_err(|e| Error::new(format!("could not load the NeoForge version list: {}", e)))?;
            for v in xml_versions(&xml) {
                if let Some(mc) = neoforge_mc(&v) {
                    let lower = v.to_lowercase();
                    let beta = lower.contains("beta") || lower.contains("alpha") || lower.contains("rc");
                    out.push(Entry { mc, id: v, beta });
                }
            }
        } else {
            let xml = get_text(&format!("{}/maven-metadata.xml", FORGE_MAVEN))
                .map_err(|e| Error::new(format!("could not load the Forge version list: {}", e)))?;
            for v in xml_versions(&xml) {
                if let Some((mc, id)) = parse_forge(&v) {
                    if mc_at_least(&mc, FORGE_MIN_MC) {
                        out.push(Entry { mc, id, beta: false });
                    }
                }
            }
        }
        out.reverse(); // metadata lists oldest first
        self.idx_cache.lock().unwrap().insert(key, (Instant::now(), out.clone()));
        Ok(out)
    }

    /// Minecraft versions Forge / NeoForge exist for.
    pub fn installer_games(&self, loader: &str) -> Result<Vec<String>> {
        let idx = self.installer_index(loader)?;
        let mut seen = HashSet::new();
        Ok(idx.into_iter().filter(|e| seen.insert(e.mc.clone())).map(|e| e.mc).collect())
    }

    /// Releases for one Minecraft version, newest first.
    pub fn installer_versions(&self, loader: &str, mc: &str) -> Result<Vec<LoaderVer>> {
        let list: Vec<Entry> = self.installer_index(loader)?.into_iter().filter(|e| e.mc == mc).collect();
        // Forge publishes which build it recommends; NeoForge's newest non-beta build is the pick.
        let mut promo: Option<String> = None;
        if loader == "forge" {
            #[derive(Deserialize, Default)]
            #[serde(default)]
            struct P {
                promos: std::collections::HashMap<String, String>,
            }
            if let Ok(p) = http::get_json::<P>(FORGE_PROMOS) {
                promo = p.promos.get(&format!("{}-recommended", mc)).cloned();
            }
        }
        let mut out = Vec::new();
        let mut rec = false;
        for e in list {
            let is_promo = match &promo {
                Some(p) => e.id == *p || e.id.starts_with(&format!("{}-", p)),
                None => false,
            };
            let recommended = if promo.is_some() { is_promo } else { !e.beta && !rec };
            if recommended {
                rec = true;
            }
            let mut label = e.id.clone();
            if loader == "forge" {
                // old versions look like 10.13.4.1614-1.7.10: show only the loader part
                if let Some(s) = label.strip_suffix(&format!("-{}", mc)) {
                    label = s.to_string();
                }
            }
            if e.beta {
                label.push_str(" (beta)");
            }
            out.push(LoaderVer { id: e.id, label, stable: !e.beta, recommended });
        }
        Ok(out)
    }

    /* ---------- installing ---------- */

    fn candidate_ids(&self, loader: &str, mc: &str, id: &str) -> Vec<String> {
        if loader == "neoforge" {
            vec![format!("neoforge-{}", id)]
        } else {
            let short = id.strip_suffix(&format!("-{}", mc)).unwrap_or(id);
            vec![
                format!("{}-forge-{}", mc, short),
                format!("{}-forge{}-{}", mc, short, mc),
                format!("{}-Forge{}", mc, id),
                format!("{}-Forge{}-{}", mc, short, mc),
                format!("{}-forge-{}", mc, id),
            ]
        }
    }

    fn installed_profile(&self, ids: &[String]) -> Option<String> {
        for id in ids {
            let p = self.shared.join("versions").join(id).join(format!("{}.json", id));
            if p.is_file() {
                return Some(id.clone());
            }
        }
        None
    }

    fn version_dirs(&self) -> HashSet<String> {
        let mut s = HashSet::new();
        if let Ok(rd) = fs::read_dir(self.shared.join("versions")) {
            for e in rd.flatten() {
                s.insert(e.file_name().to_string_lossy().to_string());
            }
        }
        s
    }

    /// Makes sure the Forge / NeoForge profile for this instance exists and returns its version id.
    /// The vanilla client jar and `java` must already be in place.
    pub fn install_installer_loader(
        &self,
        loader: &str,
        mc: &str,
        id: &str,
        java: &str,
        run: &Run,
    ) -> Result<String> {
        let name = if loader == "neoforge" { "NeoForge" } else { "Forge" };
        let marker = self.shared.join("loaders").join(format!("{}-{}-{}.id", loader, mc, id));
        if let Ok(s) = fs::read_to_string(&marker) {
            let s = s.trim().to_string();
            if self.installed_profile(&[s.clone()]).is_some() {
                return Ok(s);
            }
        }
        let cands = self.candidate_ids(loader, mc, id);
        if let Some(found) = self.installed_profile(&cands) {
            let _ = fs::create_dir_all(marker.parent().unwrap());
            let _ = fs::write(&marker, &found);
            return Ok(found);
        }

        // 1. the installer jar
        let jar = self.shared.join("installers").join(format!("{}-{}-{}-installer.jar", loader, mc, id));
        run.set_phase(&format!("Downloading {} installer", name), 0);
        http::fetch(&installer_url(loader, mc, id), &jar, 0, "")
            .map_err(|e| Error::new(format!("could not download the {} installer: {}", name, e)))?;

        // 2. the installer expects an official-launcher-style folder
        let profiles = self.shared.join("launcher_profiles.json");
        if !profiles.exists() {
            fs::write(&profiles, "{\"profiles\":{},\"settings\":{},\"version\":3}")?;
        }

        // 3. run it
        let before = self.version_dirs();
        run.set_phase(&format!("Installing {} (this can take a few minutes)", name), 0);
        run.log_line(&format!("[launcher] Running the {} installer", name));
        let mut child = Command::new(java)
            .arg("-Djava.awt.headless=true")
            .arg("-jar")
            .arg(&jar)
            .arg("--installClient")
            .arg(&self.shared)
            .current_dir(&self.shared)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| Error::new(format!("could not start Java for the {} installer: {}", name, e)))?;
        let out = child.stdout.take();
        let err = child.stderr.take();
        let mut last: Vec<String> = Vec::new();
        let status = std::thread::scope(|sc| {
            let mut hs = Vec::new();
            if let Some(o) = out {
                hs.push(sc.spawn(move || pipe_lines(o, run)));
            }
            if let Some(e) = err {
                hs.push(sc.spawn(move || pipe_lines(e, run)));
            }
            let st = child.wait();
            for h in hs {
                if let Ok(v) = h.join() {
                    last.extend(v);
                }
            }
            st
        })?;
        if !status.success() {
            let hint = last.iter().rev().find(|l| !l.trim().is_empty()).cloned().unwrap_or_default();
            let _ = fs::remove_file(&jar); // a damaged download would fail again
            return Err(Error::new(format!(
                "the {} installer failed (exit {}). {}",
                name,
                status.code().unwrap_or(-1),
                hint
            )));
        }

        // 4. find what it made
        let found = self.installed_profile(&cands).or_else(|| {
            let mut new: Vec<String> = self.version_dirs().difference(&before).cloned().collect();
            new.sort();
            new.into_iter().find(|d| self.installed_profile(&[d.clone()]).is_some())
        });
        match found {
            Some(f) => {
                let _ = fs::create_dir_all(marker.parent().unwrap());
                let _ = fs::write(&marker, &f);
                Ok(f)
            }
            None => Err(Error::new(format!("the {} installer finished but did not create a game profile", name))),
        }
    }
}

/// Copies a stream line by line into the console and returns the last few lines.
pub fn pipe_lines<R: std::io::Read>(r: R, run: &Run) -> Vec<String> {
    let mut tail: Vec<String> = Vec::new();
    for line in BufReader::new(r).lines().map_while(|l| l.ok()) {
        run.log_line(&line);
        tail.push(line);
        if tail.len() > 6 {
            tail.remove(0);
        }
    }
    tail
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn xml() {
        let x = "<metadata><versioning><latest>9</latest><versions><version>1.20.1-47.2.0</version><version>1.20.1-47.3.0</version></versions></versioning></metadata>";
        assert_eq!(xml_versions(x), vec!["1.20.1-47.2.0", "1.20.1-47.3.0"]);
    }

    #[test]
    fn forge_parse() {
        assert_eq!(parse_forge("1.20.1-47.3.0"), Some(("1.20.1".into(), "47.3.0".into())));
        assert_eq!(parse_forge("1.7.10-10.13.4.1614-1.7.10"), Some(("1.7.10".into(), "10.13.4.1614-1.7.10".into())));
        assert_eq!(parse_forge("1.7.10_pre4-10.12.2.1149-prerelease"), None);
        assert!(mc_at_least("1.12.2", FORGE_MIN_MC));
        assert!(mc_at_least("1.21", FORGE_MIN_MC));
        assert!(!mc_at_least("1.6.4", FORGE_MIN_MC));
        assert!(mc_at_least("26.1", FORGE_MIN_MC));
    }

    #[test]
    fn neoforge_versions() {
        assert_eq!(neoforge_mc("21.1.172").as_deref(), Some("1.21.1"));
        assert_eq!(neoforge_mc("21.0.5-beta").as_deref(), Some("1.21"));
        assert_eq!(neoforge_mc("20.4.237").as_deref(), Some("1.20.4"));
        assert_eq!(neoforge_mc("26.1.0.10-beta").as_deref(), Some("26.1"));
        assert_eq!(neoforge_mc("26.1.2.5").as_deref(), Some("26.1.2"));
        assert_eq!(neoforge_mc("0.25w14craftmine.3-beta"), None);
    }

    #[test]
    fn urls() {
        assert_eq!(
            installer_url("forge", "1.20.1", "47.3.0"),
            "https://maven.minecraftforge.net/net/minecraftforge/forge/1.20.1-47.3.0/forge-1.20.1-47.3.0-installer.jar"
        );
        assert_eq!(
            installer_url("neoforge", "1.21.1", "21.1.172"),
            "https://maven.neoforged.net/releases/net/neoforged/neoforge/21.1.172/neoforge-21.1.172-installer.jar"
        );
    }
}
