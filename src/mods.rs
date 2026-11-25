//! Modrinth search, installing mods with their dependencies, and the mods folder.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::{Read, Write};
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::app::{App, Instance};
use crate::http;
use crate::util::{self, Error, Result};

const MODRINTH: &str = "https://api.modrinth.com/v2";

pub const SORTS: [(&str, &str); 5] = [
    ("relevance", "Relevance"),
    ("downloads", "Most downloaded"),
    ("follows", "Most followed"),
    ("newest", "Newest"),
    ("updated", "Recently updated"),
];

pub const CATEGORIES: [(&str, &str); 19] = [
    ("", "All categories"),
    ("adventure", "Adventure"),
    ("decoration", "Decoration"),
    ("economy", "Economy"),
    ("equipment", "Equipment"),
    ("food", "Food"),
    ("game-mechanics", "Game mechanics"),
    ("library", "Library"),
    ("magic", "Magic"),
    ("management", "Management"),
    ("minigame", "Minigame"),
    ("mobs", "Mobs"),
    ("optimization", "Optimization"),
    ("social", "Social"),
    ("storage", "Storage"),
    ("technology", "Technology"),
    ("transportation", "Transportation"),
    ("utility", "Utility"),
    ("worldgen", "World generation"),
];

pub const NO_LOADER_MSG: &str = "Mods need a Fabric, Quilt, Forge or NeoForge instance. Create one with one of those loaders.";

fn cdn_ok(raw: &str) -> bool {
    raw.starts_with("https://cdn.modrinth.com/")
}

/* ------------------------------------------------------------------ */
/* Installed mods bookkeeping                                          */
/* ------------------------------------------------------------------ */

/// One installed mod, remembered in the instance's mods.json.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ModEntry {
    #[serde(rename = "projectId")]
    pub project_id: String,
    pub title: String,
    #[serde(rename = "iconUrl")]
    pub icon_url: String,
    pub version: String,
    pub file: String,
    pub dependency: bool,
    pub managed: bool,
}

/// Whether an instance's loader can run mods at all.
pub fn is_modded(loader: &str) -> bool {
    matches!(loader, "fabric" | "quilt" | "forge" | "neoforge")
}

/// The loader names an instance can run. Quilt runs Fabric mods too.
pub fn mod_loaders(inst: &Instance) -> Vec<String> {
    match inst.loader.as_str() {
        "fabric" => vec!["fabric".into()],
        "quilt" => vec!["quilt".into(), "fabric".into()],
        "forge" => vec!["forge".into()],
        "neoforge" => vec!["neoforge".into()],
        _ => Vec::new(),
    }
}

/// One search result.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Hit {
    #[serde(rename = "project_id")]
    pub id: String,
    pub slug: String,
    pub title: String,
    pub description: String,
    #[serde(rename = "icon_url", deserialize_with = "util::null_default")]
    pub icon: String,
    pub author: String,
    pub downloads: i64,
    pub follows: i64,
    pub categories: Vec<String>,
}

impl Hit {
    pub fn url(&self) -> String {
        format!("https://modrinth.com/mod/{}", self.slug)
    }
}

pub struct SearchParams {
    pub query: String,
    pub instance: Option<Instance>,
    pub compat: bool,
    pub index: String,
    pub offset: usize,
    pub category: String,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct SearchReply {
    hits: Vec<Hit>,
    total_hits: i64,
}

#[derive(Deserialize, Default, Clone)]
#[serde(default)]
struct ModFileInfo {
    hashes: Hashes,
    url: String,
    filename: String,
    primary: bool,
    size: i64,
}
#[derive(Deserialize, Default, Clone)]
#[serde(default)]
struct Hashes {
    sha1: String,
}
#[derive(Deserialize, Default, Clone)]
#[serde(default)]
struct ModDep {
    version_id: Option<String>,
    project_id: Option<String>,
    dependency_type: String,
}
#[derive(Deserialize, Default, Clone)]
#[serde(default)]
struct ModVersion {
    id: String,
    project_id: String,
    version_number: String,
    version_type: String,
    files: Vec<ModFileInfo>,
    dependencies: Vec<ModDep>,
}

#[derive(Clone, Default)]
struct DepRef {
    project: String,
    version: String,
}

struct Resolved {
    title: String,
    icon: String,
    version: String,
    file: String,
    url: String,
    sha1: String,
    size: i64,
    deps: Vec<DepRef>,
}

impl App {
    pub fn mods_dir(&self, id: &str) -> PathBuf {
        self.game_dir(id).join("mods")
    }
    fn mods_file(&self, id: &str) -> PathBuf {
        self.inst_dir(id).join("mods.json")
    }

    fn load_mods(&self, id: &str) -> HashMap<String, ModEntry> {
        match fs::read(self.mods_file(id)) {
            Ok(b) => serde_json::from_slice(&b).unwrap_or_default(),
            Err(_) => HashMap::new(),
        }
    }

    fn save_mods(&self, id: &str, m: &HashMap<String, ModEntry>) -> Result<()> {
        let b = serde_json::to_vec_pretty(m)?;
        fs::write(self.mods_file(id), b)?;
        Ok(())
    }

    pub fn list_mods(&self, id: &str) -> Result<Vec<ModEntry>> {
        let inst = self.load_instance(id)?;
        let known = self.load_mods(&inst.id);
        let by_file: HashMap<String, ModEntry> = known.values().map(|e| (e.file.clone(), e.clone())).collect();
        let mut out = Vec::new();
        if let Ok(rd) = fs::read_dir(self.mods_dir(&inst.id)) {
            for e in rd.flatten() {
                let n = e.file_name().to_string_lossy().to_string();
                let is_dir = e.file_type().map(|t| t.is_dir()).unwrap_or(false);
                if is_dir || !n.to_lowercase().ends_with(".jar") {
                    continue;
                }
                match by_file.get(&n) {
                    Some(m) => out.push(m.clone()),
                    None => out.push(ModEntry {
                        title: n.trim_end_matches(".jar").to_string(),
                        file: n.clone(),
                        ..Default::default()
                    }),
                }
            }
        }
        out.sort_by(|a, b| a.title.to_lowercase().cmp(&b.title.to_lowercase()));
        Ok(out)
    }

    /* ---------- search ---------- */

    pub fn search_mods(&self, p: &SearchParams) -> Result<(Vec<Hit>, i64)> {
        let mut facets: Vec<Vec<String>> = vec![vec!["project_type:mod".into()]];
        if let Some(inst) = &p.instance {
            if p.compat {
                facets.push(vec![format!("versions:{}", inst.mc)]);
                let ls = mod_loaders(inst);
                if !ls.is_empty() {
                    facets.push(ls.iter().map(|l| format!("categories:{}", l)).collect());
                }
            }
        }
        if !p.category.is_empty() {
            if !util::valid_category(&p.category) {
                return Err(Error::new("bad category"));
            }
            facets.push(vec![format!("categories:{}", p.category)]);
        }
        let index = if SORTS.iter().any(|s| s.0 == p.index) { p.index.as_str() } else { "relevance" };
        let offset = if p.offset > 9000 { 0 } else { p.offset };
        let fj = serde_json::to_string(&facets)?;
        let u = format!(
            "{}/search?query={}&facets={}&limit=20&offset={}&index={}",
            MODRINTH,
            util::url_encode(&p.query),
            util::url_encode(&fj),
            offset,
            index
        );
        let raw: SearchReply =
            http::get_json(&u).map_err(|e| Error::new(format!("could not reach Modrinth: {}", e)))?;
        Ok((raw.hits, raw.total_hits))
    }

    /* ---------- resolving and installing ---------- */

    fn pick_mod_version(&self, pid: &str, vid: &str, mc: &str, loaders: &[String]) -> Result<ModVersion> {
        if !vid.is_empty() {
            if !util::valid_token(vid) {
                return Err(Error::new("bad version id"));
            }
            return http::get_json(&format!("{}/version/{}", MODRINTH, util::url_encode(vid)));
        }
        let lj = serde_json::to_string(loaders)?;
        let gj = serde_json::to_string(&[mc])?;
        let u = format!(
            "{}/project/{}/version?loaders={}&game_versions={}",
            MODRINTH,
            util::url_encode(pid),
            util::url_encode(&lj),
            util::url_encode(&gj)
        );
        let vs: Vec<ModVersion> = http::get_json(&u)?;
        if vs.is_empty() {
            return Err(Error::new(format!(
                "no version of this mod works with Minecraft {} on {}",
                mc,
                loaders.join("/")
            )));
        }
        for want in ["release", "beta"] {
            if let Some(v) = vs.iter().find(|v| v.version_type == want) {
                return Ok(v.clone());
            }
        }
        Ok(vs[0].clone())
    }

    fn resolve_modrinth(&self, r: &DepRef, inst: &Instance, loaders: &[String]) -> Result<Resolved> {
        let v = self.pick_mod_version(&r.project, &r.version, &inst.mc, loaders)?;
        let pid = if r.project.is_empty() { v.project_id.clone() } else { r.project.clone() };
        let mut file: Option<&ModFileInfo> = None;
        for f in &v.files {
            if f.filename.to_lowercase().ends_with(".jar") && (file.is_none() || f.primary) {
                file = Some(f);
            }
        }
        let f = file.ok_or_else(|| Error::new("that version has no downloadable .jar file"))?;

        #[derive(Deserialize, Default)]
        #[serde(default)]
        struct Proj {
            title: String,
            icon_url: Option<String>,
        }
        // cosmetic; failure is fine
        let proj: Proj = http::get_json(&format!("{}/project/{}", MODRINTH, util::url_encode(&pid))).unwrap_or_default();

        let mut deps = Vec::new();
        for d in &v.dependencies {
            if d.dependency_type != "required" {
                continue;
            }
            let mut dr = DepRef {
                project: d.project_id.clone().unwrap_or_default(),
                version: d.version_id.clone().unwrap_or_default(),
            };
            if dr.project.is_empty() && dr.version.is_empty() {
                continue;
            }
            if dr.project.is_empty() {
                // only a version id: look it up to learn the project
                let dv = self.pick_mod_version("", &dr.version, &inst.mc, loaders)?;
                dr.project = dv.project_id;
            }
            deps.push(dr);
        }
        Ok(Resolved {
            title: proj.title,
            icon: proj.icon_url.unwrap_or_default(),
            version: v.version_number.clone(),
            file: f.filename.clone(),
            url: f.url.clone(),
            sha1: f.hashes.sha1.clone(),
            size: f.size,
            deps,
        })
    }

    fn install_one(
        &self,
        inst: &Instance,
        loaders: &[String],
        mods: &mut HashMap<String, ModEntry>,
        done: &mut HashSet<String>,
        added: &mut Vec<ModEntry>,
        r: &DepRef,
        dep: bool,
        depth: usize,
    ) -> Result<()> {
        if !done.insert(r.project.clone()) {
            return Ok(());
        }
        if depth > 6 || done.len() > 40 {
            return Err(Error::new("this mod has too many dependencies"));
        }
        if !util::valid_token(&r.project) {
            return Err(Error::new("bad project id"));
        }
        if let Some(ex) = mods.get(&r.project) {
            if self.mods_dir(&inst.id).join(&ex.file).exists() {
                return Ok(()); // already installed
            }
        }
        let mut rs = self.resolve_modrinth(r, inst, loaders)?;
        if !util::valid_mod_file(&rs.file) {
            return Err(Error::new(format!("refusing unsafe file name {:?}", rs.file)));
        }
        if !cdn_ok(&rs.url) {
            return Err(Error::new(format!("refusing to download from an untrusted address: {}", rs.url)));
        }
        if rs.title.is_empty() {
            rs.title = rs.file.clone();
        }
        let dir = self.mods_dir(&inst.id);
        fs::create_dir_all(&dir)?;
        http::fetch(&rs.url, &dir.join(&rs.file), rs.size, &rs.sha1)
            .map_err(|e| Error::new(format!("download of {} failed: {}", rs.title, e)))?;
        let e = ModEntry {
            project_id: r.project.clone(),
            title: rs.title.clone(),
            icon_url: rs.icon.clone(),
            version: rs.version.clone(),
            file: rs.file.clone(),
            dependency: dep,
            managed: true,
        };
        mods.insert(r.project.clone(), e.clone());
        added.push(e);
        self.save_mods(&inst.id, mods)?;
        for d in &rs.deps {
            self.install_one(inst, loaders, mods, done, added, d, true, depth + 1)
                .map_err(|e| Error::new(format!("required dependency failed: {}", e)))?;
        }
        Ok(())
    }

    /// Install a Modrinth project and its required dependencies. Returns what was added.
    pub fn install_mod(&self, id: &str, project_id: &str) -> Result<Vec<ModEntry>> {
        let inst = self.load_instance(id)?;
        let loaders = mod_loaders(&inst);
        if loaders.is_empty() {
            return Err(Error::new(NO_LOADER_MSG));
        }
        if self.run_for(id).status().state == "running" {
            return Err(Error::new("Close the game before changing mods."));
        }
        if !util::valid_token(project_id) {
            return Err(Error::new("bad request"));
        }
        let _g = self.mod_lock.lock().unwrap();
        let mut mods = self.load_mods(&inst.id);
        let mut done = HashSet::new();
        let mut added = Vec::new();
        let r = DepRef { project: project_id.to_string(), version: String::new() };
        self.install_one(&inst, &loaders, &mut mods, &mut done, &mut added, &r, false, 0)?;
        Ok(added)
    }

    pub fn remove_mod(&self, id: &str, file: &str) -> Result<()> {
        let inst = self.load_instance(id)?;
        if !util::valid_mod_file(file) || file.contains('/') || file.contains('\\') {
            return Err(Error::new("bad file name"));
        }
        if self.run_for(id).status().state == "running" {
            return Err(Error::new("Close the game before changing mods."));
        }
        let _g = self.mod_lock.lock().unwrap();
        match fs::remove_file(self.mods_dir(&inst.id).join(file)) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e.into()),
        }
        let mut mods = self.load_mods(&inst.id);
        mods.retain(|_, e| e.file != file);
        self.save_mods(&inst.id, &mods)?;
        Ok(())
    }

    /// Copy a .jar from the computer into the instance's mods folder (works for any site).
    pub fn add_mod_file(&self, id: &str, src: &std::path::Path) -> Result<String> {
        let inst = self.load_instance(id)?;
        if mod_loaders(&inst).is_empty() {
            return Err(Error::new(NO_LOADER_MSG));
        }
        if self.run_for(id).status().state == "running" {
            return Err(Error::new("Close the game before changing mods."));
        }
        let name = src.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
        if !util::valid_mod_file(&name) {
            return Err(Error::new("That file name isn't allowed. Mod files must end in .jar."));
        }
        let mut f = fs::File::open(src)?;
        let len = f.metadata()?.len();
        if len > 256 << 20 {
            return Err(Error::new("That file is too big to be a mod."));
        }
        let mut head = [0u8; 4];
        if f.read_exact(&mut head).is_err() || &head != b"PK\x03\x04" {
            return Err(Error::new("That doesn't look like a .jar file."));
        }
        let dir = self.mods_dir(&inst.id);
        fs::create_dir_all(&dir)?;
        let dest = dir.join(&name);
        if dest.exists() {
            return Err(Error::new("A file with that name is already in the mods folder."));
        }
        let tmp = dir.join(format!("{}.part", name));
        let res: Result<()> = (|| {
            let mut out = fs::File::create(&tmp)?;
            out.write_all(&head)?;
            std::io::copy(&mut f, &mut out)?;
            out.flush()?;
            Ok(())
        })();
        if let Err(e) = res {
            let _ = fs::remove_file(&tmp);
            return Err(Error::new(format!("could not save the file: {}", e)));
        }
        if let Err(e) = fs::rename(&tmp, &dest) {
            let _ = fs::remove_file(&tmp);
            return Err(e.into());
        }
        Ok(name)
    }
}
