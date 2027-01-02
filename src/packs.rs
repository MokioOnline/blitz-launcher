//! Texture packs: kept unpacked in `<data>/texturepacks/<id>/`, exported or installed as .zip.
//!
//! Vanilla textures come from the Minecraft client jar of a chosen version, so users can start
//! from the real texture and change it.

use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::app::App;
use crate::http;
use crate::util::{Error, Result};

/// Minecraft versions offered for new packs, with the `pack_format` each one needs.
pub const FORMATS: [(&str, u32); 20] = [
    ("1.21.5", 55),
    ("1.21.4", 46),
    ("1.21.3", 42),
    ("1.21.1", 34),
    ("1.21", 34),
    ("1.20.6", 32),
    ("1.20.4", 22),
    ("1.20.2", 18),
    ("1.20.1", 15),
    ("1.19.4", 13),
    ("1.19.2", 9),
    ("1.18.2", 8),
    ("1.17.1", 7),
    ("1.16.5", 6),
    ("1.15.2", 5),
    ("1.14.4", 4),
    ("1.13.2", 4),
    ("1.12.2", 3),
    ("1.10.2", 2),
    ("1.8.9", 1),
];

/// Texture sizes (pixels wide) the editor offers. Vanilla is 16.
pub const RESOLUTIONS: [u32; 6] = [16, 32, 64, 128, 256, 512];

pub fn format_for(mc: &str) -> u32 {
    FORMATS.iter().find(|(v, _)| *v == mc).map(|(_, f)| *f).unwrap_or_else(|| pack_format_of(mc))
}

/// The `pack_format` of any release (1.x.y). Newer or unreadable versions get the newest known one.
pub fn pack_format_of(mc: &str) -> u32 {
    let mut it = mc.split('.');
    let (Some("1"), Some(minor)) = (it.next(), it.next()) else { return 75 };
    let (Ok(m), p) = (minor.parse::<u32>(), it.next().and_then(|x| x.parse::<u32>().ok()).unwrap_or(0)) else { return 75 };
    match (m, p) {
        (0..=8, _) => 1,
        (9..=10, _) => 2,
        (11..=12, _) => 3,
        (13..=14, _) => 4,
        (15, _) | (16, 0..=1) => 5,
        (16, _) => 6,
        (17, _) => 7,
        (18, _) => 8,
        (19, 0..=2) => 9,
        (19, 3) => 12,
        (19, _) => 13,
        (20, 0..=1) => 15,
        (20, 2) => 18,
        (20, 3..=4) => 22,
        (20, _) => 32,
        (21, 0..=1) => 34,
        (21, 2..=3) => 42,
        (21, 4) => 46,
        (21, 5) => 55,
        (21, 6) => 63,
        (21, 7..=8) => 64,
        (21, 9..=10) => 69,
        _ => 75,
    }
}

/// The `pack` section of a `pack.mcmeta` that says: made for every Minecraft version. `pack_format`
/// is the one number older versions (before 1.20.2) compare; newer ones read the wide range.
pub fn wide_pack_section(format: u32, description: serde_json::Value) -> serde_json::Value {
    serde_json::json!({
        "pack_format": format,
        "description": description,
        "supported_formats": {"min_inclusive": 1, "max_inclusive": 9999},
        "min_format": 1,
        "max_format": 9999
    })
}

/// Rewrite the `pack.mcmeta` inside a texture pack .zip so Minecraft shows it as compatible with every
/// version. The pack's own description is kept. Returns false when there was nothing to change
/// (no readable pack.mcmeta), true when the file was rewritten.
pub fn declare_all_versions(zip_path: &Path, format: u32) -> Result<bool> {
    use std::io::Read;
    let mut zin = zip::ZipArchive::new(fs::File::open(zip_path)?).map_err(|_| Error::new("not a zip file"))?;
    let mut idx = None;
    for i in 0..zin.len() {
        if zin.by_index_raw(i).map(|e| e.name() == "pack.mcmeta").unwrap_or(false) {
            idx = Some(i);
            break;
        }
    }
    let Some(idx) = idx else { return Ok(false) };
    let mut raw = Vec::new();
    {
        let mut e = zin.by_index(idx).map_err(|_| Error::new("damaged pack.mcmeta"))?;
        if e.size() > 1 << 20 {
            return Ok(false);
        }
        e.read_to_end(&mut raw)?;
    }
    let text = String::from_utf8_lossy(&raw);
    let Ok(mut v) = serde_json::from_str::<serde_json::Value>(text.trim_start_matches('\u{feff}')) else { return Ok(false) };
    let desc = v.pointer("/pack/description").cloned().unwrap_or_else(|| serde_json::json!(""));
    let Some(obj) = v.as_object_mut() else { return Ok(false) };
    obj.insert("pack".into(), wide_pack_section(format, desc));
    let new_meta = serde_json::to_vec_pretty(&v)?;
    let tmp = zip_path.with_extension("zip.part");
    let res: Result<()> = (|| {
        let mut zout = zip::ZipWriter::new(fs::File::create(&tmp)?);
        let opts = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
        for i in 0..zin.len() {
            if i == idx {
                zout.start_file("pack.mcmeta", opts).map_err(|e| Error::new(e.to_string()))?;
                zout.write_all(&new_meta)?;
            } else {
                let e = zin.by_index_raw(i).map_err(|e| Error::new(e.to_string()))?;
                zout.raw_copy_file(e).map_err(|e| Error::new(e.to_string()))?;
            }
        }
        zout.finish().map_err(|e| Error::new(e.to_string()))?;
        Ok(())
    })();
    match res {
        Ok(()) => {
            fs::rename(&tmp, zip_path)?;
            Ok(true)
        }
        Err(e) => {
            let _ = fs::remove_file(&tmp);
            Err(e)
        }
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct PackInfo {
    #[serde(skip)]
    pub id: String,
    pub name: String,
    pub description: String,
    pub mc: String,
    /// Width in pixels that new textures open at (16 is vanilla).
    #[serde(default = "default_res")]
    pub res: u32,
    #[serde(skip)]
    pub format: u32,
}

fn default_res() -> u32 {
    16
}

/// How an animated texture plays: frames are stacked in the PNG, this file says how fast.
#[derive(Clone, Debug, PartialEq)]
pub struct Anim {
    pub frametime: u32,
    pub interpolate: bool,
    /// Frame order from the file; empty means top to bottom.
    pub order: Vec<usize>,
    /// How long each frame in `order` lasts in ticks (0: the default `frametime`).
    pub times: Vec<u32>,
    /// Frame width and height when the file gives them (frames are square otherwise).
    pub size: Option<(u32, u32)>,
}

/// What the studio saves next to an animated texture.
#[derive(Clone, Debug, PartialEq)]
pub struct AnimSave {
    pub frametime: u32,
    pub interpolate: bool,
    pub frame_w: u32,
    pub frame_h: u32,
    /// Ticks for each frame (0: the default). Empty or all zero: every frame lasts `frametime`.
    pub times: Vec<u32>,
}

impl AnimSave {
    /// The `.png.mcmeta` text Minecraft reads.
    pub fn to_json(&self) -> serde_json::Value {
        let mut a = serde_json::json!({"frametime": self.frametime.max(1), "interpolate": self.interpolate});
        if self.frame_w != self.frame_h {
            // frames that are not squares must say how big they are
            a["width"] = self.frame_w.into();
            a["height"] = self.frame_h.into();
        }
        if self.times.iter().any(|t| *t > 0) {
            let list: Vec<serde_json::Value> = self
                .times
                .iter()
                .enumerate()
                .map(|(i, t)| if *t > 0 { serde_json::json!({"index": i, "time": t}) } else { serde_json::json!(i) })
                .collect();
            a["frames"] = list.into();
        }
        serde_json::json!({"animation": a})
    }
}

/// Reads a `.png.mcmeta` file.
pub fn parse_anim(bytes: &[u8]) -> Option<Anim> {
    let v: serde_json::Value = serde_json::from_slice(bytes).ok()?;
    let a = v.get("animation")?;
    let mut order = Vec::new();
    let mut times = Vec::new();
    if let Some(list) = a.get("frames").and_then(|f| f.as_array()) {
        for e in list {
            if let Some(i) = e.as_u64().or_else(|| e.get("index").and_then(|i| i.as_u64())) {
                order.push(i as usize);
                times.push(e.get("time").and_then(|t| t.as_u64()).unwrap_or(0).min(100_000) as u32);
            }
        }
    }
    let dim = |k: &str| a.get(k).and_then(|x| x.as_u64()).filter(|n| (1..=65536).contains(n)).map(|n| n as u32);
    let size = match (dim("width"), dim("height")) {
        (Some(w), Some(h)) => Some((w, h)),
        _ => None,
    };
    Some(Anim {
        times,
        size,
        frametime: a.get("frametime").and_then(|t| t.as_u64()).unwrap_or(1).clamp(1, 1000) as u32,
        interpolate: a.get("interpolate").and_then(|i| i.as_bool()).unwrap_or(false),
        order,
    })
}

/// A texture name like `block/oak_planks`: lower-case letters, digits and `_ - . /` only.
pub fn valid_rel(s: &str) -> bool {
    !s.is_empty()
        && s.len() < 200
        && !s.starts_with('/')
        && !s.ends_with('/')
        && !s.contains("..")
        && !s.contains("//")
        && s.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '_' | '-' | '.' | '/'))
}

fn slug(name: &str) -> String {
    let mut s: String = name
        .to_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    while s.contains("--") {
        s = s.replace("--", "-");
    }
    let s = s.trim_matches('-').to_string();
    let s: String = s.chars().take(40).collect();
    if s.is_empty() {
        "pack".to_string()
    } else {
        s
    }
}

fn walk(dir: &Path, base: &Path, out: &mut Vec<String>) {
    if let Ok(rd) = fs::read_dir(dir) {
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                walk(&p, base, out);
            } else if p.extension().map(|x| x == "png").unwrap_or(false) {
                if let Ok(rel) = p.strip_prefix(base) {
                    let r = rel.to_string_lossy().replace('\\', "/");
                    out.push(r.trim_end_matches(".png").to_string());
                }
            }
        }
    }
}

/// 1.13 and newer name enabled packs `file/<name>`; older versions use the bare file name.
fn uses_file_prefix(mc: &str) -> bool {
    if let Some(rest) = mc.strip_prefix("1.") {
        let minor: u32 = rest.split(|c: char| !c.is_ascii_digit()).next().and_then(|n| n.parse().ok()).unwrap_or(99);
        return minor >= 13;
    }
    true
}

pub(crate) fn enable_in_options(gd: &Path, zip_name: &str, mc: &str) -> Result<()> {
    let p = gd.join("options.txt");
    let text = fs::read_to_string(&p).unwrap_or_default();
    let prefix = uses_file_prefix(mc);
    let entry = if prefix { format!("file/{}", zip_name) } else { zip_name.to_string() };
    let mut found = false;
    let mut out: Vec<String> = Vec::new();
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix("resourcePacks:") {
            found = true;
            let mut list: Vec<String> = serde_json::from_str(rest).unwrap_or_default();
            list.retain(|e| *e != entry);
            if prefix && !list.iter().any(|e| e == "vanilla") {
                list.insert(0, "vanilla".to_string());
            }
            list.push(entry.clone());
            out.push(format!("resourcePacks:{}", serde_json::to_string(&list)?));
        } else {
            out.push(line.to_string());
        }
    }
    if !found {
        let list: Vec<String> = if prefix { vec!["vanilla".to_string(), entry] } else { vec![entry] };
        out.push(format!("resourcePacks:{}", serde_json::to_string(&list)?));
    }
    fs::write(&p, out.join("\n") + "\n")?;
    Ok(())
}

pub type Jar = zip::ZipArchive<fs::File>;

const TEX_ROOT: &str = "assets/minecraft/textures/";

impl App {
    pub fn packs_dir(&self) -> PathBuf {
        self.root.join("texturepacks")
    }

    pub fn pack_dir(&self, id: &str) -> PathBuf {
        self.packs_dir().join(id)
    }

    fn pack_tex_dir(&self, id: &str) -> PathBuf {
        self.pack_dir(id).join("assets").join("minecraft").join("textures")
    }

    pub fn pack_texture_file(&self, id: &str, rel: &str) -> Result<PathBuf> {
        if !crate::util::valid_id(id) || !valid_rel(rel) {
            return Err(Error::new("bad texture name"));
        }
        Ok(self.pack_tex_dir(id).join(format!("{}.png", rel)))
    }

    pub fn list_packs(&self) -> Vec<PackInfo> {
        let mut out = Vec::new();
        if let Ok(rd) = fs::read_dir(self.packs_dir()) {
            for e in rd.flatten() {
                let id = e.file_name().to_string_lossy().to_string();
                if !crate::util::valid_id(&id) {
                    continue;
                }
                if let Ok(b) = fs::read(e.path().join("blitz-pack.json")) {
                    if let Ok(mut p) = serde_json::from_slice::<PackInfo>(&b) {
                        p.id = id;
                        p.format = format_for(&p.mc);
                        out.push(p);
                    }
                }
            }
        }
        out.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
        out
    }

    pub fn save_pack(&self, p: &PackInfo) -> Result<()> {
        let dir = self.pack_dir(&p.id);
        fs::create_dir_all(&dir)?;
        fs::write(dir.join("blitz-pack.json"), serde_json::to_vec_pretty(p)?)?;
        let meta = serde_json::json!({"pack": wide_pack_section(format_for(&p.mc), serde_json::json!(p.description))});
        fs::write(dir.join("pack.mcmeta"), serde_json::to_vec_pretty(&meta)?)?;
        Ok(())
    }

    pub fn create_pack(&self, name: &str, description: &str, mc: &str) -> Result<PackInfo> {
        let name = name.trim();
        if name.is_empty() {
            return Err(Error::new("Give your pack a name first."));
        }
        let base = slug(name);
        let mut id = base.clone();
        let mut n = 2;
        while self.pack_dir(&id).exists() {
            id = format!("{}-{}", base, n);
            n += 1;
        }
        let p = PackInfo {
            id,
            name: name.chars().take(60).collect(),
            description: description.trim().chars().take(120).collect(),
            mc: mc.to_string(),
            res: default_res(),
            format: format_for(mc),
        };
        self.save_pack(&p)?;
        Ok(p)
    }

    pub fn delete_pack(&self, id: &str) -> Result<()> {
        if !crate::util::valid_id(id) {
            return Err(Error::new("bad pack"));
        }
        fs::remove_dir_all(self.pack_dir(id))?;
        Ok(())
    }

    pub fn list_pack_textures(&self, id: &str) -> Vec<String> {
        let base = self.pack_tex_dir(id);
        let mut v = Vec::new();
        walk(&base, &base, &mut v);
        v.sort();
        v
    }

    pub fn read_pack_texture(&self, id: &str, rel: &str) -> Option<Vec<u8>> {
        fs::read(self.pack_texture_file(id, rel).ok()?).ok()
    }

    /// The `.png.mcmeta` next to a texture, if it has one.
    pub fn read_pack_meta(&self, id: &str, rel: &str) -> Option<Vec<u8>> {
        fs::read(meta_path(&self.pack_texture_file(id, rel).ok()?)).ok()
    }

    /// Saves a texture. `anim` (frame time in ticks, blend between frames) marks it as animated:
    /// `rgba` is then all the frames stacked top to bottom.
    pub fn write_pack_texture(&self, id: &str, rel: &str, w: u32, h: u32, rgba: Vec<u8>, anim: Option<AnimSave>) -> Result<()> {
        let path = self.pack_texture_file(id, rel)?;
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let img = image::RgbaImage::from_raw(w, h, rgba).ok_or_else(|| Error::new("bad image size"))?;
        img.save(&path).map_err(|e| Error::new(format!("could not save the texture: {}", e)))?;
        match anim {
            Some(a) => {
                fs::write(meta_path(&path), serde_json::to_vec_pretty(&a.to_json())?)?;
            }
            None => {
                let _ = fs::remove_file(meta_path(&path));
            }
        }
        Ok(())
    }

    pub fn remove_pack_texture(&self, id: &str, rel: &str) -> Result<()> {
        let p = self.pack_texture_file(id, rel)?;
        let _ = fs::remove_file(meta_path(&p));
        let _ = fs::remove_file(p);
        Ok(())
    }

    /// Use a picture as the pack icon (resized to 128x128).
    pub fn set_pack_icon(&self, id: &str, src: &Path) -> Result<()> {
        if !crate::util::valid_id(id) {
            return Err(Error::new("bad pack"));
        }
        let img = image::open(src).map_err(|_| Error::new("That file is not a picture Blitz can read."))?;
        let img = img.resize_to_fill(128, 128, image::imageops::FilterType::Triangle);
        img.save(self.pack_dir(id).join("pack.png"))
            .map_err(|e| Error::new(format!("could not save the icon: {}", e)))?;
        Ok(())
    }

    pub fn pack_icon_bytes(&self, id: &str) -> Option<Vec<u8>> {
        fs::read(self.pack_dir(id).join("pack.png")).ok()
    }

    /// Write the pack as a .zip Minecraft can load.
    pub fn export_pack_zip(&self, id: &str, dest: &Path) -> Result<()> {
        self.export_pack_zip_for(id, dest, None)
    }

    /// Like `export_pack_zip`; `format` is the `pack_format` for the game it goes to (the pack's own
    /// when None). The pack.mcmeta that is written always says: works with every version.
    pub fn export_pack_zip_for(&self, id: &str, dest: &Path, format: Option<u32>) -> Result<()> {
        if !crate::util::valid_id(id) {
            return Err(Error::new("bad pack"));
        }
        let dir = self.pack_dir(id);
        if !dir.join("pack.mcmeta").is_file() {
            return Err(Error::new("pack not found"));
        }
        if let Some(parent) = dest.parent() {
            fs::create_dir_all(parent)?;
        }
        let f = fs::File::create(dest)?;
        let mut zw = zip::ZipWriter::new(f);
        let opts = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
        let mut files: Vec<PathBuf> = Vec::new();
        collect_files(&dir, &mut files);
        files.sort();
        for p in files {
            let rel = p.strip_prefix(&dir).map_err(|_| Error::new("bad path"))?.to_string_lossy().replace('\\', "/");
            if rel == "blitz-pack.json" {
                continue;
            }
            if rel == "pack.mcmeta" {
                let old: serde_json::Value = serde_json::from_slice(&fs::read(&p)?).unwrap_or_default();
                let desc = old.pointer("/pack/description").cloned().unwrap_or_else(|| serde_json::json!(""));
                let fmt = format.or_else(|| old.pointer("/pack/pack_format").and_then(|f| f.as_u64()).map(|f| f as u32)).unwrap_or(1);
                let meta = serde_json::json!({"pack": wide_pack_section(fmt, desc)});
                zw.start_file(rel, opts)?;
                zw.write_all(&serde_json::to_vec_pretty(&meta)?)?;
                continue;
            }
            zw.start_file(rel, opts)?;
            zw.write_all(&fs::read(&p)?)?;
        }
        zw.finish()?;
        Ok(())
    }

    /// Export the pack into an instance's resourcepacks folder and switch it on there.
    pub fn install_pack(&self, id: &str, inst_id: &str) -> Result<String> {
        let inst = self.load_instance(inst_id)?;
        crate::bedrock::refuse_files(&inst)?;
        let info = self
            .list_packs()
            .into_iter()
            .find(|p| p.id == id)
            .ok_or_else(|| Error::new("pack not found"))?;
        let gd = self.game_dir(inst_id);
        let zip_name = format!("{}.zip", id);
        self.export_pack_zip_for(id, &gd.join("resourcepacks").join(&zip_name), Some(format_for(&inst.mc)))?;
        enable_in_options(&gd, &zip_name, &inst.mc)?;
        Ok(format!("\"{}\" is now on in {}.", info.name, inst.name))
    }

    pub fn vanilla_jar(&self, mc: &str) -> PathBuf {
        self.shared.join("versions").join(mc).join(format!("{}.jar", mc))
    }

    /// Versions whose vanilla textures are already on disk.
    pub fn vanilla_versions(&self) -> Vec<String> {
        let mut v = Vec::new();
        if let Ok(rd) = fs::read_dir(self.shared.join("versions")) {
            for e in rd.flatten() {
                let n = e.file_name().to_string_lossy().to_string();
                if self.vanilla_jar(&n).is_file() {
                    v.push(n);
                }
            }
        }
        v.sort_by(|a, b| b.cmp(a));
        v
    }

    pub fn download_vanilla(&self, mc: &str) -> Result<()> {
        let m = self
            .manifest()
            .map_err(|e| Error::new(format!("could not reach Mojang's servers: {}", e)))?;
        let entry = m
            .versions
            .iter()
            .find(|v| v.id == mc)
            .ok_or_else(|| Error::new(format!("Minecraft {} is not in Mojang's version list", mc)))?
            .clone();
        let vdir = self.shared.join("versions").join(mc);
        let vj = vdir.join(format!("{}.json", mc));
        http::fetch(&entry.url, &vj, 0, &entry.sha1)?;
        let v = crate::launch::read_version(&vj)?;
        let c = v
            .downloads
            .client
            .ok_or_else(|| Error::new("this version has no client download"))?;
        http::fetch(&c.url, &self.vanilla_jar(mc), c.size, &c.sha1)
    }
}

fn meta_path(png: &Path) -> PathBuf {
    let mut s = png.as_os_str().to_os_string();
    s.push(".mcmeta");
    PathBuf::from(s)
}

fn collect_files(dir: &Path, out: &mut Vec<PathBuf>) {
    if let Ok(rd) = fs::read_dir(dir) {
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                collect_files(&p, out);
            } else {
                out.push(p);
            }
        }
    }
}

/// Open a client jar and list its textures (names without folder prefix and `.png`).
pub fn open_vanilla(path: &Path) -> Result<(Jar, Vec<String>)> {
    let mut z = zip::ZipArchive::new(fs::File::open(path)?)?;
    let mut names: Vec<String> = Vec::new();
    for i in 0..z.len() {
        if let Ok(f) = z.by_index(i) {
            let n = f.name().to_string();
            if let Some(rest) = n.strip_prefix(TEX_ROOT) {
                if let Some(stem) = rest.strip_suffix(".png") {
                    if valid_rel(stem) {
                        names.push(stem.to_string());
                    }
                }
            }
        }
    }
    names.sort();
    Ok((z, names))
}

fn read_entry(z: &mut Jar, name: &str) -> Option<Vec<u8>> {
    let mut f = z.by_name(name).ok()?;
    let mut b = Vec::new();
    f.read_to_end(&mut b).ok()?;
    Some(b)
}

pub fn read_vanilla(z: &mut Jar, rel: &str) -> Option<Vec<u8>> {
    valid_rel(rel).then(|| read_entry(z, &format!("{}{}.png", TEX_ROOT, rel))).flatten()
}

/// The animation file of a vanilla texture, if it has one.
pub fn read_vanilla_meta(z: &mut Jar, rel: &str) -> Option<Vec<u8>> {
    valid_rel(rel).then(|| read_entry(z, &format!("{}{}.png.mcmeta", TEX_ROOT, rel))).flatten()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_app(tag: &str) -> (PathBuf, std::sync::Arc<App>) {
        let root = std::env::temp_dir().join(format!("blitz-packtest-{}-{}", tag, std::process::id()));
        let _ = fs::remove_dir_all(&root);
        (root.clone(), App::new(root))
    }

    #[test]
    fn animation_files_follow_minecraft_rules() {
        // square frames, one speed: nothing extra
        let a = AnimSave { frametime: 3, interpolate: true, frame_w: 16, frame_h: 16, times: vec![0, 0] };
        let j = a.to_json();
        assert_eq!(j["animation"]["frametime"], 3);
        assert!(j["animation"].get("width").is_none() && j["animation"].get("frames").is_none());
        // frames that are not square must give their size; own times go in a frames list
        let b = AnimSave { frametime: 2, interpolate: false, frame_w: 16, frame_h: 32, times: vec![0, 10, 0] };
        let j = b.to_json();
        assert_eq!((j["animation"]["width"].as_u64(), j["animation"]["height"].as_u64()), (Some(16), Some(32)));
        let back = parse_anim(&serde_json::to_vec(&j).unwrap()).unwrap();
        assert_eq!(back.size, Some((16, 32)));
        assert_eq!(back.order, vec![0, 1, 2]);
        assert_eq!(back.times, vec![0, 10, 0]);
        // a vanilla-style file with mixed entries
        let v = parse_anim(br#"{"animation":{"frametime":5,"frames":[0,{"index":2,"time":40},1]}}"#).unwrap();
        assert_eq!((v.order, v.times), (vec![0, 2, 1], vec![0, 40, 0]));
    }

    #[test]
    fn an_animated_texture_survives_saving_and_opening_again() {
        let (root, app) = temp_app("anim");
        let pack = app.create_pack("Anim test", "", "1.21.1").unwrap();
        // three frames of 4 wide x 6 tall, each a different colour
        let mut strip = Vec::new();
        for c in [10u8, 20, 30] {
            strip.extend(std::iter::repeat([c, 0, 0, 255]).take(4 * 6).flatten());
        }
        let save = AnimSave { frametime: 4, interpolate: true, frame_w: 4, frame_h: 6, times: vec![0, 12, 0] };
        app.write_pack_texture(&pack.id, "block/test_anim", 4, 18, strip.clone(), Some(save)).unwrap();
        let png = app.read_pack_texture(&pack.id, "block/test_anim").unwrap();
        let img = image::load_from_memory(&png).unwrap().to_rgba8();
        assert_eq!((img.width(), img.height()), (4, 18));
        assert_eq!(img.as_raw(), &strip);
        let meta = app.read_pack_meta(&pack.id, "block/test_anim").unwrap();
        let a = parse_anim(&meta).unwrap();
        assert_eq!((a.frametime, a.interpolate, a.size), (4, true, Some((4, 6))));
        assert_eq!(a.times, vec![0, 12, 0]);
        // saving it as a still picture removes the animation file
        app.write_pack_texture(&pack.id, "block/test_anim", 4, 6, strip[..4 * 6 * 4].to_vec(), None).unwrap();
        assert!(app.read_pack_meta(&pack.id, "block/test_anim").is_none());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn every_pack_says_it_works_with_every_version() {
        assert_eq!((pack_format_of("1.8.9"), pack_format_of("1.12.2"), pack_format_of("1.16.5")), (1, 3, 6));
        assert_eq!((pack_format_of("1.20.1"), pack_format_of("1.20.2"), pack_format_of("1.21.1")), (15, 18, 34));
        assert_eq!(pack_format_of("1.9.4"), 2, "versions that are not in the picker list work too");
        assert_eq!(pack_format_of("24w14a"), 75, "unreadable versions get the newest");
        let (root, app) = temp_app("wide");
        let pack = app.create_pack("Wide", "my pack", "1.20.1").unwrap();
        let meta: serde_json::Value = serde_json::from_slice(&fs::read(app.pack_dir(&pack.id).join("pack.mcmeta")).unwrap()).unwrap();
        let p = &meta["pack"];
        assert_eq!((p["pack_format"].as_u64(), p["description"].as_str()), (Some(15), Some("my pack")));
        assert_eq!(p["supported_formats"]["min_inclusive"], 1);
        assert_eq!(p["supported_formats"]["max_inclusive"], 9999);
        assert_eq!((p["min_format"].as_u64(), p["max_format"].as_u64()), (Some(1), Some(9999)));
        // the zip that goes to a game uses that game's number but still says every version
        let zip = root.join("out.zip");
        app.export_pack_zip_for(&pack.id, &zip, Some(34)).unwrap();
        let mut z = zip::ZipArchive::new(fs::File::open(&zip).unwrap()).unwrap();
        let mut s = String::new();
        z.by_name("pack.mcmeta").unwrap().read_to_string(&mut s).unwrap();
        let m: serde_json::Value = serde_json::from_str(&s).unwrap();
        assert_eq!((m["pack"]["pack_format"].as_u64(), m["pack"]["max_format"].as_u64()), (Some(34), Some(9999)));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn a_downloaded_pack_is_rewritten_to_say_every_version() {
        let (root, _app) = temp_app("zip");
        fs::create_dir_all(&root).unwrap();
        let path = root.join("Fancy.zip");
        {
            let mut w = zip::ZipWriter::new(fs::File::create(&path).unwrap());
            let o = zip::write::SimpleFileOptions::default();
            w.start_file("pack.mcmeta", o).unwrap();
            w.write_all(br#"{"pack":{"pack_format":9,"description":"Fancy textures"}}"#).unwrap();
            w.start_file("assets/minecraft/textures/block/stone.png", o).unwrap();
            w.write_all(b"png-bytes").unwrap();
            w.finish().unwrap();
        }
        assert!(declare_all_versions(&path, 34).unwrap());
        let mut z = zip::ZipArchive::new(fs::File::open(&path).unwrap()).unwrap();
        let mut s = String::new();
        z.by_name("pack.mcmeta").unwrap().read_to_string(&mut s).unwrap();
        let m: serde_json::Value = serde_json::from_str(&s).unwrap();
        assert_eq!(m["pack"]["description"], "Fancy textures");
        assert_eq!((m["pack"]["pack_format"].as_u64(), m["pack"]["min_format"].as_u64(), m["pack"]["max_format"].as_u64()), (Some(34), Some(1), Some(9999)));
        let mut png = Vec::new();
        z.by_name("assets/minecraft/textures/block/stone.png").unwrap().read_to_end(&mut png).unwrap();
        assert_eq!(png, b"png-bytes", "the textures are untouched");
        // a zip without a readable pack.mcmeta is left alone
        let other = root.join("Other.zip");
        {
            let mut w = zip::ZipWriter::new(fs::File::create(&other).unwrap());
            w.start_file("readme.txt", zip::write::SimpleFileOptions::default()).unwrap();
            w.write_all(b"x").unwrap();
            w.finish().unwrap();
        }
        assert!(!declare_all_versions(&other, 34).unwrap());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn names_and_versions() {
        assert!(valid_rel("block/oak_planks"));
        assert!(!valid_rel("../x"));
        assert!(!valid_rel("Block/Stone"));
        assert_eq!(format_for("1.20.1"), 15);
        assert_eq!(slug("My  Cool Pack!"), "my-cool-pack");
        assert!(uses_file_prefix("1.20.1"));
        assert!(!uses_file_prefix("1.12.2"));
    }

    #[test]
    fn animation_files() {
        let a = parse_anim(br#"{"animation":{"frametime":3,"interpolate":true,"frames":[0,{"index":2,"time":4},1]}}"#).unwrap();
        assert_eq!(a, Anim { frametime: 3, interpolate: true, order: vec![0, 2, 1], times: vec![0, 4, 0], size: None });
        let b = parse_anim(br#"{"animation":{}}"#).unwrap();
        assert_eq!((b.frametime, b.interpolate, b.order.len()), (1, false, 0));
        assert!(parse_anim(b"{}").is_none());
    }
}
