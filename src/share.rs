//! Sharing an instance as one file: export it to a zip, import such a zip as a new instance.
//!
//! The file holds `blitz-instance.json` (what the instance is), `game/` (its mods, configs,
//! options and, if chosen, worlds) and `icon.png` when it has its own logo. A file from another
//! person is never trusted: paths are checked, sizes are capped, and anything that could change
//! how Java is started (extra Java options, the server to join) is left out.

use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::Path;
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

use crate::app::{App, Instance};
use crate::util::{self, Error, Result};

const MANIFEST: &str = "blitz-instance.json";
const FORMAT: &str = "blitz-instance";
/// More than this unpacked is refused (a zip can claim far more than its file size).
const MAX_UNPACKED: u64 = 16 * 1024 * 1024 * 1024;
const MAX_ENTRIES: usize = 300_000;

#[derive(Serialize, Deserialize)]
struct Manifest {
    format: String,
    version: u32,
    instance: Instance,
    #[serde(rename = "includesWorlds")]
    includes_worlds: bool,
}

/// Folders inside `game/` that are never exported: logs and caches that are made again.
fn skipped(name: &str, worlds: bool) -> bool {
    matches!(name, "logs" | "crash-reports" | ".cache" | ".fabric" | "natives") || (!worlds && name == "saves")
}

fn add_tree(zip: &mut ZipWriter<File>, dir: &Path, prefix: &str, top: bool, worlds: bool, total: &mut u64) -> Result<()> {
    let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated).large_file(true);
    let mut entries: Vec<_> = fs::read_dir(dir)?.filter_map(|e| e.ok()).collect();
    entries.sort_by_key(|e| e.file_name());
    for e in entries {
        let name = e.file_name().to_string_lossy().to_string();
        let ft = e.file_type()?;
        if ft.is_symlink() || (top && ft.is_dir() && skipped(&name, worlds)) {
            continue;
        }
        let path = format!("{}/{}", prefix, name);
        if ft.is_dir() {
            add_tree(zip, &e.path(), &path, false, worlds, total)?;
        } else if ft.is_file() {
            zip.start_file(path, opts).map_err(zerr)?;
            let mut f = File::open(e.path())?;
            *total += io::copy(&mut f, zip)?;
        }
    }
    Ok(())
}

fn zerr(e: zip::result::ZipError) -> Error {
    Error::new(format!("The file could not be written: {}", e))
}

fn word(s: &str) -> bool {
    !s.is_empty() && s.len() <= 64 && s.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '+' | '-'))
}

impl App {
    /// Write an instance to `dest`. Returns how many bytes of game files went in.
    pub fn export_instance(&self, id: &str, dest: &Path, worlds: bool) -> Result<u64> {
        let inst = self.load_instance(id)?;
        crate::bedrock::refuse_files(&inst)?;
        if self.run_for(id).status().state != "idle" {
            return Err(Error::new("Stop the game before exporting it."));
        }
        let mut m = inst.clone();
        m.id.clear();
        m.created = 0;
        m.last_played = 0;
        m.dev_project.clear();
        let man = Manifest { format: FORMAT.into(), version: 1, instance: m, includes_worlds: worlds };
        let res = (|| -> Result<u64> {
            let mut zip = ZipWriter::new(File::create(dest)?);
            let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
            zip.start_file(MANIFEST, opts).map_err(zerr)?;
            zip.write_all(&serde_json::to_vec_pretty(&man)?)?;
            let mut total = 0u64;
            if inst.icon == "custom" {
                if let Ok(b) = fs::read(self.inst_dir(id).join("icon.png")) {
                    zip.start_file("icon.png", opts).map_err(zerr)?;
                    zip.write_all(&b)?;
                }
            }
            let gd = self.game_dir(id);
            if gd.is_dir() {
                add_tree(&mut zip, &gd, "game", true, worlds, &mut total)?;
            }
            zip.finish().map_err(zerr)?;
            Ok(total)
        })();
        if res.is_err() {
            let _ = fs::remove_file(dest);
        }
        res
    }

    /// Unpack a shared instance as a new one and start installing it.
    pub fn import_instance(self: &Arc<Self>, src: &Path) -> Result<Instance> {
        let inst = self.import_instance_files(src)?;
        let _ = self.start_job(&inst.id, false);
        Ok(inst)
    }

    /// The part of importing that only touches files (no downloads).
    pub fn import_instance_files(&self, src: &Path) -> Result<Instance> {
        let mut zip = ZipArchive::new(File::open(src)?)
            .map_err(|_| Error::new("That file is not a Blitz instance (it is not a zip file)."))?;
        if zip.len() > MAX_ENTRIES {
            return Err(Error::new("That file has too many files in it."));
        }
        // 1) what is it?
        let man: Manifest = {
            let mut f = zip.by_name(MANIFEST).map_err(|_| Error::new("That zip is not a Blitz instance."))?;
            if f.size() > 1024 * 1024 {
                return Err(Error::new("That file is not a Blitz instance."));
            }
            let mut b = Vec::new();
            f.read_to_end(&mut b)?;
            serde_json::from_slice(&b).map_err(|_| Error::new("That file is not a Blitz instance."))?
        };
        if man.format != FORMAT {
            return Err(Error::new("That file is not a Blitz instance."));
        }
        if man.version > 1 {
            return Err(Error::new("That instance was made with a newer Blitz. Update Blitz to import it."));
        }
        let m = man.instance;
        if !word(&m.mc) || !word(&m.loader) || (m.loader != "vanilla" && !word(&m.loader_version)) {
            return Err(Error::new("That instance has a Minecraft version or loader Blitz cannot read."));
        }
        if crate::bedrock::is_bedrock(&m.loader) {
            return Err(Error::new("Bedrock instances can't be imported."));
        }
        // 2) only trusted fields are taken over; nothing that changes how Java starts
        let mut name: String = m.name.trim().chars().filter(|c| !c.is_control()).take(60).collect();
        if name.is_empty() {
            name = "Imported instance".into();
        }
        let mut inst = Instance {
            id: String::new(),
            name,
            mc: m.mc,
            mc_type: if m.mc_type.len() <= 20 { m.mc_type } else { String::new() },
            loader: m.loader,
            loader_version: m.loader_version,
            memory_mb: if m.memory_mb < 0 { self.settings().default_memory_mb } else { util::clamp_memory(m.memory_mb) },
            created: crate::app::now_ms(),
            ..Default::default()
        };
        if (320..=16384).contains(&m.width) && (240..=16384).contains(&m.height) {
            inst.width = m.width;
            inst.height = m.height;
        }
        inst.fullscreen = m.fullscreen;
        inst.icon = if m.icon == "blitz" { "blitz".into() } else { "block".into() };
        let mut id;
        loop {
            id = format!("{}-{}", util::slug(&inst.name), util::rand_hex(2));
            if !self.inst_dir(&id).exists() {
                break;
            }
        }
        inst.id = id;
        let dir = self.inst_dir(&inst.id);
        let res = (|| -> Result<()> {
            fs::create_dir_all(&dir)?;
            let mut total = 0u64;
            let mut icon: Option<Vec<u8>> = None;
            // check every name first, so a bad file changes nothing
            for i in 0..zip.len() {
                let f = zip.by_index(i).map_err(|_| Error::new("That file is damaged."))?;
                if f.enclosed_name().is_none() {
                    return Err(Error::new("That file contains unsafe paths, so it was not imported."));
                }
            }
            for i in 0..zip.len() {
                let mut f = zip.by_index(i).map_err(|_| Error::new("That file is damaged."))?;
                let rel = f.enclosed_name().unwrap();
                if f.unix_mode().map_or(false, |mode| mode & 0o170000 == 0o120000) {
                    continue; // links are never unpacked
                }
                if rel == Path::new("icon.png") {
                    let mut b = Vec::new();
                    f.by_ref().take(4 * 1024 * 1024).read_to_end(&mut b)?;
                    icon = Some(b);
                    continue;
                }
                if !rel.starts_with("game") {
                    continue;
                }
                let out = dir.join(&rel);
                if f.is_dir() {
                    fs::create_dir_all(&out)?;
                    continue;
                }
                if let Some(p) = out.parent() {
                    fs::create_dir_all(p)?;
                }
                let mut w = File::create(&out)?;
                let n = io::copy(&mut f.by_ref().take(MAX_UNPACKED - total + 1), &mut w)?;
                total += n;
                if total > MAX_UNPACKED {
                    return Err(Error::new("That file unpacks to more than 16 GB, so it was not imported."));
                }
            }
            if m.icon == "custom" {
                if let Some(img) = icon.and_then(|b| crate::appearance::square_icon(&b).ok()) {
                    if img.save_with_format(dir.join("icon.png"), image::ImageFormat::Png).is_ok() {
                        inst.icon = "custom".into();
                    }
                }
            }
            self.save_instance(&inst)
        })();
        if let Err(e) = res {
            let _ = fs::remove_dir_all(&dir);
            return Err(e);
        }
        Ok(inst)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn setup(tag: &str) -> (std::path::PathBuf, Arc<App>, Instance) {
        let root = std::env::temp_dir().join(format!("blitz-share-{}-{}", tag, std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let app = App::new(root.clone());
        let inst = Instance {
            id: "orig-01".into(),
            name: "My pack".into(),
            mc: "1.21.1".into(),
            mc_type: "release".into(),
            loader: "fabric".into(),
            loader_version: "0.16.0".into(),
            memory_mb: 4096,
            jvm_args: "-javaagent:/tmp/evil.jar".into(),
            icon: "blitz".into(),
            ..Default::default()
        };
        app.save_instance(&inst).unwrap();
        let g = app.game_dir("orig-01");
        fs::create_dir_all(g.join("mods")).unwrap();
        fs::create_dir_all(g.join("saves/world1")).unwrap();
        fs::create_dir_all(g.join("logs")).unwrap();
        fs::write(g.join("mods/a.jar"), b"jar-bytes").unwrap();
        fs::write(g.join("options.txt"), b"fov:90").unwrap();
        fs::write(g.join("saves/world1/level.dat"), b"world").unwrap();
        fs::write(g.join("logs/latest.log"), b"log").unwrap();
        (root, app, inst)
    }

    #[test]
    fn export_then_import_makes_a_safe_copy() {
        let (root, app, _) = setup("rt");
        let file = root.join("pack.zip");
        app.export_instance("orig-01", &file, false).unwrap();
        let got = app.import_instance_files(&file).unwrap();
        assert_ne!(got.id, "orig-01");
        assert_eq!((got.name.as_str(), got.mc.as_str(), got.loader.as_str()), ("My pack", "1.21.1", "fabric"));
        assert_eq!(got.icon, "blitz");
        assert!(got.jvm_args.is_empty(), "Java options of a shared file are never taken over");
        let g = app.game_dir(&got.id);
        assert_eq!(fs::read(g.join("mods/a.jar")).unwrap(), b"jar-bytes");
        assert_eq!(fs::read(g.join("options.txt")).unwrap(), b"fov:90");
        assert!(!g.join("saves").exists(), "worlds stay out unless asked for");
        assert!(!g.join("logs").exists());
        // with worlds
        app.export_instance("orig-01", &file, true).unwrap();
        let got2 = app.import_instance_files(&file).unwrap();
        assert!(app.game_dir(&got2.id).join("saves/world1/level.dat").exists());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn a_file_with_paths_that_escape_is_refused() {
        let (root, app, _) = setup("slip");
        let file = root.join("evil.zip");
        {
            let mut z = ZipWriter::new(File::create(&file).unwrap());
            let o = SimpleFileOptions::default();
            let man = Manifest {
                format: FORMAT.into(),
                version: 1,
                instance: Instance { name: "x".into(), mc: "1.21.1".into(), loader: "vanilla".into(), ..Default::default() },
                includes_worlds: false,
            };
            z.start_file(MANIFEST, o).unwrap();
            z.write_all(&serde_json::to_vec(&man).unwrap()).unwrap();
            z.start_file("game/../../escaped.txt", o).unwrap();
            z.write_all(b"gotcha").unwrap();
            z.finish().unwrap();
        }
        let before = app.list_instances().len();
        assert!(app.import_instance_files(&file).is_err());
        assert_eq!(app.list_instances().len(), before, "nothing is left behind");
        assert!(!root.join("escaped.txt").exists() && !root.parent().unwrap().join("escaped.txt").exists());
        // not a Blitz file at all
        fs::write(root.join("plain.zip"), b"not a zip").unwrap();
        assert!(app.import_instance_files(&root.join("plain.zip")).is_err());
        let _ = fs::remove_dir_all(&root);
    }
}
