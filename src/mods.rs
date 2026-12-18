//! Modrinth and CurseForge search, installing mods with their dependencies, and the mods folder.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::{Read, Write};
use std::path::PathBuf;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use crate::app::{App, Instance};
use crate::http;
use crate::util::{self, Error, Result};

const MODRINTH: &str = "https://api.modrinth.com/v2";
const CURSEFORGE: &str = "https://api.curseforge.com/v1";
/// CurseForge's numbers for Minecraft and for its "Mods" section.
const CF_GAME: u32 = 432;
const CF_MODS_CLASS: u32 = 6;
const CF_PACKS_CLASS: u32 = 12;

/// CurseForge's sort fields (the number is what its API wants).
pub const CF_SORTS: [(&str, &str); 5] = [
    ("13", "Relevance"),
    ("6", "Most downloaded"),
    ("2", "Popularity"),
    ("11", "Newest"),
    ("3", "Recently updated"),
];

/// The CurseForge API key: `CURSEFORGE_API_KEY` in the environment, else the one the release
/// build was given. Never stored in the source.
pub fn curseforge_key() -> Option<String> {
    let k = std::env::var("CURSEFORGE_API_KEY").ok().or_else(|| option_env!("CURSEFORGE_API_KEY").map(String::from))?;
    let k = k.trim().to_string();
    if k.is_empty() {
        None
    } else {
        Some(k)
    }
}

pub const NO_CF_KEY_MSG: &str = "CurseForge isn't available in this build (it has no API key).";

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

/// Modrinth's categories for texture packs.
pub const PACK_CATEGORIES: [(&str, &str); 22] = [
    ("", "All categories"),
    ("vanilla-like", "Vanilla-like"),
    ("realistic", "Realistic"),
    ("simplistic", "Simplistic"),
    ("themed", "Themed"),
    ("cursed", "Cursed"),
    ("16x", "16x"),
    ("32x", "32x"),
    ("64x", "64x"),
    ("128x", "128x"),
    ("256x", "256x"),
    ("blocks", "Blocks"),
    ("items", "Items"),
    ("entities", "Mobs"),
    ("gui", "Interface"),
    ("environment", "Environment"),
    ("fonts", "Fonts"),
    ("decoration", "Decoration"),
    ("combat", "Combat"),
    ("audio", "Audio"),
    ("tweaks", "Tweaks"),
    ("utility", "Utility"),
];

pub const NO_LOADER_MSG: &str = "Mods need a Fabric, Quilt, Forge or NeoForge instance. Create one with one of those loaders.";

fn cdn_ok(raw: &str, curseforge: bool) -> bool {
    if curseforge {
        matches!(util::https_host(raw), Some("edge.forgecdn.net") | Some("mediafilez.forgecdn.net"))
    } else {
        raw.starts_with("https://cdn.modrinth.com/")
    }
}

/// `cf:` and the CurseForge project number: how CurseForge mods are named in the launcher,
/// so they can never be mixed up with a Modrinth id.
fn valid_cf_id(s: &str) -> bool {
    match s.strip_prefix("cf:") {
        Some(n) => !n.is_empty() && n.len() <= 10 && n.chars().all(|c| c.is_ascii_digit()),
        None => false,
    }
}

fn valid_project(s: &str) -> bool {
    valid_cf_id(s) || util::valid_token(s)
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
    /// "modrinth" or "curseforge" (empty in older records, which were all Modrinth).
    pub source: String,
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
    /// What Modrinth calls this project: "mod", "resourcepack" and so on.
    pub project_type: String,
    /// "curseforge" for CurseForge results (empty for Modrinth).
    #[serde(skip)]
    pub source: String,
    /// The mod's page, when it is not the Modrinth one.
    #[serde(skip)]
    pub link: String,
    /// The author does not allow other apps to download it: it can only be opened on the site.
    #[serde(skip)]
    pub external_only: bool,
}

impl Hit {
    pub fn url(&self) -> String {
        if !self.link.is_empty() {
            return self.link.clone();
        }
        let kind = if self.project_type == "resourcepack" { "resourcepack" } else { "mod" };
        format!("https://modrinth.com/{}/{}", kind, self.slug)
    }
}

pub struct SearchParams {
    pub query: String,
    pub instance: Option<Instance>,
    pub compat: bool,
    pub index: String,
    pub offset: usize,
    pub category: String,
    /// Search CurseForge instead of Modrinth.
    pub curseforge: bool,
    /// Look for texture packs instead of mods.
    pub pack: bool,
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

/* ---------- CurseForge replies ---------- */

#[derive(Deserialize, Default, Clone)]
#[serde(default)]
struct CfAsset {
    #[serde(rename = "thumbnailUrl", deserialize_with = "util::null_default")]
    thumb: String,
}
#[derive(Deserialize, Default, Clone)]
#[serde(default)]
struct CfName {
    #[serde(deserialize_with = "util::null_default")]
    name: String,
}
#[derive(Deserialize, Default, Clone)]
#[serde(default)]
struct CfLinks {
    #[serde(rename = "websiteUrl", deserialize_with = "util::null_default")]
    website: String,
}
#[derive(Deserialize, Default, Clone)]
#[serde(default)]
struct CfMod {
    id: i64,
    #[serde(deserialize_with = "util::null_default")]
    name: String,
    #[serde(deserialize_with = "util::null_default")]
    slug: String,
    #[serde(deserialize_with = "util::null_default")]
    summary: String,
    #[serde(rename = "downloadCount")]
    downloads: f64,
    logo: Option<CfAsset>,
    #[serde(deserialize_with = "util::null_default")]
    authors: Vec<CfName>,
    #[serde(deserialize_with = "util::null_default")]
    categories: Vec<CfName>,
    links: Option<CfLinks>,
    #[serde(rename = "allowModDistribution")]
    allow: Option<bool>,
}
#[derive(Deserialize, Default)]
#[serde(default)]
struct CfPage {
    #[serde(rename = "totalCount")]
    total: i64,
}
#[derive(Deserialize, Default)]
#[serde(default)]
struct CfSearch {
    #[serde(deserialize_with = "util::null_default")]
    data: Vec<CfMod>,
    pagination: Option<CfPage>,
}
#[derive(Deserialize, Default)]
#[serde(default)]
struct CfOne {
    data: CfMod,
}
#[derive(Deserialize, Default, Clone)]
#[serde(default)]
struct CfHash {
    #[serde(deserialize_with = "util::null_default")]
    value: String,
    algo: i32,
}
#[derive(Deserialize, Default, Clone)]
#[serde(default)]
struct CfDep {
    #[serde(rename = "modId")]
    mod_id: i64,
    #[serde(rename = "relationType")]
    relation: i32,
}
#[derive(Deserialize, Default, Clone)]
#[serde(default)]
struct CfFile {
    #[serde(rename = "displayName", deserialize_with = "util::null_default")]
    display_name: String,
    #[serde(rename = "fileName", deserialize_with = "util::null_default")]
    file_name: String,
    #[serde(rename = "releaseType")]
    release: i32,
    #[serde(rename = "downloadUrl")]
    download_url: Option<String>,
    #[serde(deserialize_with = "util::null_default")]
    hashes: Vec<CfHash>,
    #[serde(rename = "fileLength")]
    length: i64,
    #[serde(rename = "fileDate", deserialize_with = "util::null_default")]
    date: String,
    #[serde(rename = "isAvailable")]
    available: Option<bool>,
    #[serde(deserialize_with = "util::null_default")]
    dependencies: Vec<CfDep>,
}
#[derive(Deserialize, Default)]
#[serde(default)]
struct CfFiles {
    #[serde(deserialize_with = "util::null_default")]
    data: Vec<CfFile>,
}

/// The loader number CurseForge uses (Quilt runs Fabric mods).
fn cf_loader(inst: &Instance) -> Option<u32> {
    match inst.loader.as_str() {
        "fabric" | "quilt" => Some(4),
        "forge" => Some(1),
        "neoforge" => Some(6),
        _ => None,
    }
}

fn cf_get<T: DeserializeOwned>(path: &str) -> Result<T> {
    let key = curseforge_key().ok_or_else(|| Error::new(NO_CF_KEY_MSG))?;
    http::get_json_with(&format!("{}{}", CURSEFORGE, path), &[("x-api-key", key.as_str())])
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
        if p.curseforge {
            return self.search_curseforge(p);
        }
        let ptype = if p.pack { "resourcepack" } else { "mod" };
        let mut facets: Vec<Vec<String>> = vec![vec![format!("project_type:{}", ptype)]];
        if let Some(inst) = &p.instance {
            if p.compat {
                facets.push(vec![format!("versions:{}", inst.mc)]);
                // texture packs do not depend on a mod loader
                let ls = if p.pack { Vec::new() } else { mod_loaders(inst) };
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

    fn search_curseforge(&self, p: &SearchParams) -> Result<(Vec<Hit>, i64)> {
        if curseforge_key().is_none() {
            return Err(Error::new(NO_CF_KEY_MSG));
        }
        let sort = CF_SORTS.iter().find(|s| s.0 == p.index).map(|s| s.0).unwrap_or("13");
        let offset = if p.offset > 9000 { 0 } else { p.offset };
        let mut u = format!(
            "/mods/search?gameId={}&classId={}&pageSize=20&index={}&sortField={}&sortOrder=desc&searchFilter={}",
            CF_GAME,
            if p.pack { CF_PACKS_CLASS } else { CF_MODS_CLASS },
            offset,
            sort,
            util::url_encode(p.query.trim())
        );
        if let Some(inst) = &p.instance {
            if p.compat {
                u.push_str(&format!("&gameVersion={}", util::url_encode(&inst.mc)));
                // CurseForge only accepts a loader together with a game version
                if let Some(l) = cf_loader(inst).filter(|_| !p.pack) {
                    u.push_str(&format!("&modLoaderType={}", l));
                }
            }
        }
        let raw: CfSearch = cf_get(&u).map_err(|e| Error::new(format!("could not reach CurseForge: {}", e)))?;
        let total = raw.pagination.map(|pg| pg.total).unwrap_or(0);
        let hits = raw
            .data
            .into_iter()
            .filter(|m| m.id > 0)
            .map(|m| {
                let link = m.links.as_ref().map(|l| l.website.clone()).filter(|w| !w.is_empty()).unwrap_or_else(|| {
                    format!("https://www.curseforge.com/minecraft/{}/{}", if p.pack { "texture-packs" } else { "mc-mods" }, m.slug)
                });
                Hit {
                    id: format!("cf:{}", m.id),
                    slug: m.slug.clone(),
                    title: m.name.clone(),
                    description: m.summary.clone(),
                    icon: m.logo.as_ref().map(|l| l.thumb.clone()).unwrap_or_default(),
                    author: m.authors.first().map(|a| a.name.clone()).unwrap_or_default(),
                    downloads: m.downloads as i64,
                    follows: 0,
                    categories: m.categories.iter().map(|c| c.name.clone()).collect(),
                    source: "curseforge".to_string(),
                    link,
                    project_type: if p.pack { "resourcepack".into() } else { String::new() },
                    external_only: m.allow == Some(false),
                }
            })
            .collect();
        Ok((hits, total))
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

    fn resolve_curseforge(&self, r: &DepRef, inst: &Instance) -> Result<Resolved> {
        let id = r.project.strip_prefix("cf:").unwrap_or("");
        let mut q = format!("/mods/{}/files?pageSize=50&gameVersion={}", id, util::url_encode(&inst.mc));
        if let Some(l) = cf_loader(inst) {
            q.push_str(&format!("&modLoaderType={}", l));
        }
        let files: CfFiles = cf_get(&q)?;
        let mut cands: Vec<&CfFile> =
            files.data.iter().filter(|f| f.available != Some(false) && f.file_name.to_lowercase().ends_with(".jar")).collect();
        if cands.is_empty() {
            return Err(Error::new(format!(
                "no version of this mod works with Minecraft {} on {}",
                inst.mc, inst.loader
            )));
        }
        // releases before betas before alphas, newest first
        cands.sort_by(|a, b| a.release.cmp(&b.release).then(b.date.cmp(&a.date)));
        let f = cands[0];
        let url = f.download_url.clone().filter(|u| !u.is_empty()).ok_or_else(|| {
            Error::new(
                "The author of this mod doesn't allow other apps to download it. Open it on CurseForge, download the .jar yourself and use \"Add .jar file\".",
            )
        })?;
        // cosmetic; failure is fine
        let info: CfOne = cf_get(&format!("/mods/{}", id)).unwrap_or_default();
        let deps = f
            .dependencies
            .iter()
            .filter(|d| d.relation == 3 && d.mod_id > 0)
            .map(|d| DepRef { project: format!("cf:{}", d.mod_id), version: String::new() })
            .collect();
        Ok(Resolved {
            title: info.data.name.clone(),
            icon: info.data.logo.as_ref().map(|l| l.thumb.clone()).unwrap_or_default(),
            version: if f.display_name.is_empty() { f.file_name.clone() } else { f.display_name.clone() },
            file: f.file_name.clone(),
            url,
            sha1: f.hashes.iter().find(|h| h.algo == 1).map(|h| h.value.clone()).unwrap_or_default(),
            size: f.length,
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
        if !valid_project(&r.project) {
            return Err(Error::new("bad project id"));
        }
        let is_cf = r.project.starts_with("cf:");
        if let Some(ex) = mods.get(&r.project) {
            if self.mods_dir(&inst.id).join(&ex.file).exists() {
                return Ok(()); // already installed
            }
        }
        let mut rs = if is_cf { self.resolve_curseforge(r, inst)? } else { self.resolve_modrinth(r, inst, loaders)? };
        if !util::valid_mod_file(&rs.file) {
            return Err(Error::new(format!("refusing unsafe file name {:?}", rs.file)));
        }
        if !cdn_ok(&rs.url, is_cf) {
            return Err(Error::new(format!("refusing to download from an untrusted address: {}", rs.url)));
        }
        if rs.title.is_empty() {
            rs.title = rs.file.clone();
        }
        let dir = self.mods_dir(&inst.id);
        fs::create_dir_all(&dir)?;
        let dest = dir.join(&rs.file);
        let got = if is_cf {
            let key = curseforge_key().unwrap_or_default();
            http::fetch_with(&rs.url, &dest, rs.size, &rs.sha1, &[("x-api-key", key.as_str())])
        } else {
            http::fetch(&rs.url, &dest, rs.size, &rs.sha1)
        };
        got.map_err(|e| Error::new(format!("download of {} failed: {}", rs.title, e)))?;
        let e = ModEntry {
            project_id: r.project.clone(),
            title: rs.title.clone(),
            icon_url: rs.icon.clone(),
            version: rs.version.clone(),
            file: rs.file.clone(),
            dependency: dep,
            managed: true,
            source: (if is_cf { "curseforge" } else { "modrinth" }).to_string(),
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

    /// Install a Modrinth or CurseForge (`cf:<number>`) project and its required dependencies.
    /// Returns what was added.
    pub fn install_mod(&self, id: &str, project_id: &str) -> Result<Vec<ModEntry>> {
        let inst = self.load_instance(id)?;
        let loaders = mod_loaders(&inst);
        if loaders.is_empty() {
            return Err(Error::new(NO_LOADER_MSG));
        }
        if self.run_for(id).status().state == "running" {
            return Err(Error::new("Close the game before changing mods."));
        }
        if !valid_project(project_id) {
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

/* ------------------------------------------------------------------ */
/* Texture packs from Modrinth and CurseForge                          */
/* ------------------------------------------------------------------ */

impl App {
    pub fn rpacks_dir(&self, id: &str) -> PathBuf {
        self.game_dir(id).join("resourcepacks")
    }

    fn rpacks_file(&self, id: &str) -> PathBuf {
        self.inst_dir(id).join("packs.json")
    }

    fn load_rpacks(&self, id: &str) -> HashMap<String, ModEntry> {
        match fs::read(self.rpacks_file(id)) {
            Ok(b) => serde_json::from_slice(&b).unwrap_or_default(),
            Err(_) => HashMap::new(),
        }
    }

    fn save_rpacks(&self, id: &str, m: &HashMap<String, ModEntry>) -> Result<()> {
        fs::write(self.rpacks_file(id), serde_json::to_vec_pretty(m)?)?;
        Ok(())
    }

    /// The texture pack files in an instance's resourcepacks folder.
    pub fn list_rpacks(&self, id: &str) -> Result<Vec<ModEntry>> {
        let inst = self.load_instance(id)?;
        let known = self.load_rpacks(&inst.id);
        let by_file: HashMap<String, ModEntry> = known.values().map(|e| (e.file.clone(), e.clone())).collect();
        let mut out = Vec::new();
        if let Ok(rd) = fs::read_dir(self.rpacks_dir(&inst.id)) {
            for e in rd.flatten() {
                let n = e.file_name().to_string_lossy().to_string();
                let is_dir = e.file_type().map(|t| t.is_dir()).unwrap_or(false);
                if is_dir || !n.to_lowercase().ends_with(".zip") {
                    continue;
                }
                match by_file.get(&n) {
                    Some(m) => out.push(m.clone()),
                    None => out.push(ModEntry { title: n[..n.len() - 4].to_string(), file: n.clone(), ..Default::default() }),
                }
            }
        }
        out.sort_by(|a, b| a.title.to_lowercase().cmp(&b.title.to_lowercase()));
        Ok(out)
    }

    fn resolve_rpack_modrinth(&self, pid: &str, inst: &Instance) -> Result<Resolved> {
        let gj = serde_json::to_string(&[inst.mc.as_str()])?;
        let base = format!("{}/project/{}/version", MODRINTH, util::url_encode(pid));
        let mut vs: Vec<ModVersion> = http::get_json(&format!("{}?game_versions={}", base, util::url_encode(&gj)))?;
        if vs.is_empty() {
            // a pack made for another version still works, Minecraft only warns about it
            vs = http::get_json(&base)?;
        }
        if vs.is_empty() {
            return Err(Error::new("this texture pack has no downloadable version"));
        }
        let v = ["release", "beta"].iter().find_map(|w| vs.iter().find(|v| v.version_type == *w)).unwrap_or(&vs[0]).clone();
        let mut file: Option<&ModFileInfo> = None;
        for f in &v.files {
            if f.filename.to_lowercase().ends_with(".zip") && (file.is_none() || f.primary) {
                file = Some(f);
            }
        }
        let f = file.ok_or_else(|| Error::new("that version has no downloadable .zip file"))?;
        #[derive(Deserialize, Default)]
        #[serde(default)]
        struct Proj {
            title: String,
            icon_url: Option<String>,
        }
        let proj: Proj = http::get_json(&format!("{}/project/{}", MODRINTH, util::url_encode(pid))).unwrap_or_default();
        Ok(Resolved {
            title: proj.title,
            icon: proj.icon_url.unwrap_or_default(),
            version: v.version_number.clone(),
            file: f.filename.clone(),
            url: f.url.clone(),
            sha1: f.hashes.sha1.clone(),
            size: f.size,
            deps: Vec::new(),
        })
    }

    fn resolve_rpack_curseforge(&self, pid: &str, inst: &Instance) -> Result<Resolved> {
        let id = pid.strip_prefix("cf:").unwrap_or("");
        let files: CfFiles = cf_get(&format!("/mods/{}/files?pageSize=50&gameVersion={}", id, util::url_encode(&inst.mc)))?;
        let mut cands: Vec<&CfFile> =
            files.data.iter().filter(|f| f.available != Some(false) && f.file_name.to_lowercase().ends_with(".zip")).collect();
        if cands.is_empty() {
            let any: CfFiles = cf_get(&format!("/mods/{}/files?pageSize=50", id))?;
            return self.pick_rpack_cf(id, any.data.iter().filter(|f| f.available != Some(false) && f.file_name.to_lowercase().ends_with(".zip")).collect());
        }
        cands.sort_by(|a, b| a.release.cmp(&b.release).then(b.date.cmp(&a.date)));
        self.pick_rpack_cf(id, cands)
    }

    fn pick_rpack_cf(&self, id: &str, mut cands: Vec<&CfFile>) -> Result<Resolved> {
        if cands.is_empty() {
            return Err(Error::new("this texture pack has no downloadable version"));
        }
        cands.sort_by(|a, b| a.release.cmp(&b.release).then(b.date.cmp(&a.date)));
        let f = cands[0];
        let url = f.download_url.clone().filter(|u| !u.is_empty()).ok_or_else(|| {
            Error::new("The author of this texture pack doesn't allow other apps to download it. Open it on CurseForge, download the .zip yourself and use \"Add .zip file\".")
        })?;
        let info: CfOne = cf_get(&format!("/mods/{}", id)).unwrap_or_default();
        Ok(Resolved {
            title: info.data.name.clone(),
            icon: info.data.logo.as_ref().map(|l| l.thumb.clone()).unwrap_or_default(),
            version: if f.display_name.is_empty() { f.file_name.clone() } else { f.display_name.clone() },
            file: f.file_name.clone(),
            url,
            sha1: f.hashes.iter().find(|h| h.algo == 1).map(|h| h.value.clone()).unwrap_or_default(),
            size: f.length,
            deps: Vec::new(),
        })
    }

    /// Download a texture pack into the instance's resourcepacks folder.
    pub fn install_rpack(&self, id: &str, project_id: &str) -> Result<Vec<ModEntry>> {
        let inst = self.load_instance(id)?;
        if self.run_for(id).status().state == "running" {
            return Err(Error::new("Close the game before changing texture packs."));
        }
        if !valid_project(project_id) {
            return Err(Error::new("bad request"));
        }
        let _g = self.mod_lock.lock().unwrap();
        let mut packs = self.load_rpacks(&inst.id);
        if let Some(ex) = packs.get(project_id) {
            if self.rpacks_dir(&inst.id).join(&ex.file).exists() {
                return Ok(Vec::new()); // already installed
            }
        }
        let is_cf = project_id.starts_with("cf:");
        let mut rs = if is_cf { self.resolve_rpack_curseforge(project_id, &inst)? } else { self.resolve_rpack_modrinth(project_id, &inst)? };
        if !util::valid_pack_file(&rs.file) {
            return Err(Error::new(format!("refusing unsafe file name {:?}", rs.file)));
        }
        if !cdn_ok(&rs.url, is_cf) {
            return Err(Error::new(format!("refusing to download from an untrusted address: {}", rs.url)));
        }
        if rs.title.is_empty() {
            rs.title = rs.file.clone();
        }
        let dir = self.rpacks_dir(&inst.id);
        fs::create_dir_all(&dir)?;
        let dest = dir.join(&rs.file);
        let got = if is_cf {
            let key = curseforge_key().unwrap_or_default();
            http::fetch_with(&rs.url, &dest, rs.size, &rs.sha1, &[("x-api-key", key.as_str())])
        } else {
            http::fetch(&rs.url, &dest, rs.size, &rs.sha1)
        };
        got.map_err(|e| Error::new(format!("download of {} failed: {}", rs.title, e)))?;
        // shown as compatible with every version in Minecraft's pack list
        let _ = crate::packs::declare_all_versions(&dest, crate::packs::format_for(&inst.mc));
        let e = ModEntry {
            project_id: project_id.to_string(),
            title: rs.title.clone(),
            icon_url: rs.icon.clone(),
            version: rs.version.clone(),
            file: rs.file.clone(),
            dependency: false,
            managed: true,
            source: (if is_cf { "curseforge" } else { "modrinth" }).to_string(),
        };
        packs.insert(project_id.to_string(), e.clone());
        self.save_rpacks(&inst.id, &packs)?;
        Ok(vec![e])
    }

    pub fn remove_rpack(&self, id: &str, file: &str) -> Result<()> {
        let inst = self.load_instance(id)?;
        if !util::valid_pack_file(file) || file.contains('/') || file.contains('\\') {
            return Err(Error::new("bad file name"));
        }
        if self.run_for(id).status().state == "running" {
            return Err(Error::new("Close the game before changing texture packs."));
        }
        let _g = self.mod_lock.lock().unwrap();
        match fs::remove_file(self.rpacks_dir(&inst.id).join(file)) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e.into()),
        }
        let mut packs = self.load_rpacks(&inst.id);
        packs.retain(|_, e| e.file != file);
        self.save_rpacks(&inst.id, &packs)?;
        Ok(())
    }

    /// Copy a .zip texture pack from the computer into the instance's resourcepacks folder.
    pub fn add_rpack_file(&self, id: &str, src: &std::path::Path) -> Result<String> {
        let inst = self.load_instance(id)?;
        if self.run_for(id).status().state == "running" {
            return Err(Error::new("Close the game before changing texture packs."));
        }
        let name = src.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
        if !util::valid_pack_file(&name) {
            return Err(Error::new("That file name isn't allowed. Texture packs must end in .zip."));
        }
        let mut f = fs::File::open(src)?;
        if f.metadata()?.len() > 2 << 30 {
            return Err(Error::new("That file is too big to be a texture pack."));
        }
        let mut head = [0u8; 4];
        if f.read_exact(&mut head).is_err() || &head != b"PK\x03\x04" {
            return Err(Error::new("That doesn't look like a .zip file."));
        }
        let dir = self.rpacks_dir(&inst.id);
        fs::create_dir_all(&dir)?;
        let dest = dir.join(&name);
        if dest.exists() {
            return Err(Error::new("A file with that name is already in the resourcepacks folder."));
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
        let _ = crate::packs::declare_all_versions(&dest, crate::packs::format_for(&inst.mc));
        Ok(name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn texture_pack_file_names_and_links() {
        assert!(util::valid_pack_file("Faithful 64x [1.21].zip"));
        assert!(!util::valid_pack_file("../evil.zip"));
        assert!(!util::valid_pack_file("evil.jar"));
        assert!(!util::valid_pack_file("a/b.zip"));
        let h = Hit { slug: "faithful-32x".into(), project_type: "resourcepack".into(), ..Default::default() };
        assert_eq!(h.url(), "https://modrinth.com/resourcepack/faithful-32x");
        let m = Hit { slug: "sodium".into(), ..Default::default() };
        assert_eq!(m.url(), "https://modrinth.com/mod/sodium");
        for (c, _) in PACK_CATEGORIES.iter().skip(1) {
            assert!(util::valid_category(c), "{}", c);
        }
    }

    #[test]
    fn a_texture_pack_file_can_be_added_listed_and_removed() {
        let root = std::env::temp_dir().join(format!("blitz-packs-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let app = App::new(root.clone());
        let inst = Instance { id: "p1".into(), name: "x".into(), mc: "1.21.1".into(), loader: "vanilla".into(), ..Default::default() };
        app.save_instance(&inst).unwrap();
        let src = root.join("Cool Pack.zip");
        fs::write(&src, b"PK\x03\x04rest-of-zip").unwrap();
        assert_eq!(app.add_rpack_file("p1", &src).unwrap(), "Cool Pack.zip");
        assert!(app.add_rpack_file("p1", &src).is_err(), "no overwriting");
        let list = app.list_rpacks("p1").unwrap();
        assert_eq!((list.len(), list[0].title.as_str()), (1, "Cool Pack"));
        fs::write(root.join("fake.zip"), b"not a zip").unwrap();
        assert!(app.add_rpack_file("p1", &root.join("fake.zip")).is_err());
        app.remove_rpack("p1", "Cool Pack.zip").unwrap();
        assert!(app.list_rpacks("p1").unwrap().is_empty());
        assert!(app.remove_rpack("p1", "../x.zip").is_err());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn curseforge_ids_and_hosts() {
        assert!(valid_project("cf:238222"));
        assert!(valid_project("AANobbMI"));
        assert!(!valid_project("cf:"));
        assert!(!valid_project("cf:12a"));
        assert!(!valid_project("cf:../x"));
        assert!(cdn_ok("https://edge.forgecdn.net/files/1/2/a.jar", true));
        assert!(!cdn_ok("https://edge.forgecdn.net.evil.com/files/1/2/a.jar", true));
        assert!(!cdn_ok("https://cdn.modrinth.com/data/x/a.jar", true));
        assert!(cdn_ok("https://cdn.modrinth.com/data/x/a.jar", false));
        assert!(!cdn_ok("https://edge.forgecdn.net/files/1/2/a.jar", false));
    }

    #[test]
    fn reads_a_curseforge_reply() {
        let json = r#"{"data":[{"id":238222,"name":"JEI","slug":"jei","summary":"Items","downloadCount":1.5e8,
            "logo":{"thumbnailUrl":"https://media.forgecdn.net/a.png"},"authors":[{"name":"mezz"}],
            "categories":[{"name":"Utility"}],"links":{"websiteUrl":"https://www.curseforge.com/minecraft/mc-mods/jei"},
            "allowModDistribution":null}],"pagination":{"totalCount":1}}"#;
        let r: CfSearch = serde_json::from_str(json).unwrap();
        assert_eq!(r.data[0].id, 238222);
        assert_eq!(r.data[0].allow, None);
        assert_eq!(r.pagination.unwrap().total, 1);
        let f = r#"{"data":[{"displayName":"x","fileName":"x.jar","releaseType":1,"downloadUrl":null,
            "hashes":[{"value":"ab","algo":1}],"fileLength":5,"fileDate":"2024-01-01T00:00:00Z",
            "dependencies":[{"modId":9,"relationType":3}]}]}"#;
        let fs: CfFiles = serde_json::from_str(f).unwrap();
        assert!(fs.data[0].download_url.is_none());
        assert_eq!(fs.data[0].dependencies[0].relation, 3);
    }
}
