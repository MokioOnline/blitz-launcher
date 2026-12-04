//! Finding or downloading the Java the game needs.

use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

use crate::app::{App, Run, ADOPTIUM_URL};
use crate::http;
use crate::util::{self, Error, Result};

impl App {
    /// The java executable to use. A path set in Settings wins; otherwise a Temurin JRE of the
    /// exact major version Minecraft asks for is downloaded once and reused.
    pub fn resolve_java(&self, major: u32, run: &Run) -> Result<String> {
        let custom = self.settings().java_path;
        if !custom.is_empty() {
            return Ok(custom);
        }
        let mut candidates = vec![major];
        if major == 16 {
            // Java 16 builds are archived; 17 runs Minecraft 1.17 fine
            candidates.push(17);
        }
        let mut last = String::new();
        for m in candidates {
            let dir = self.shared.join("runtimes").join(format!("java-{}", m));
            if let Some(p) = find_java(&dir) {
                return Ok(p.to_string_lossy().to_string());
            }
            run.set_phase(&format!("Downloading Java {} (one time)", m), 0);
            if let Err(e) = self.download_java(m, &dir) {
                last = e.to_string();
                continue;
            }
            if let Some(p) = find_java(&dir) {
                return Ok(p.to_string_lossy().to_string());
            }
            last = "the downloaded Java archive had no java program in it".to_string();
        }
        Err(Error::new(format!(
            "could not download Java {} automatically ({}). Install Java {} yourself and set its path in Settings",
            major, last, major
        )))
    }

    fn download_java(&self, major: u32, dir: &Path) -> Result<()> {
        let osn = match std::env::consts::OS {
            "windows" => "windows",
            "macos" => "mac",
            "linux" => "linux",
            _ => "",
        };
        let arch = match std::env::consts::ARCH {
            "x86_64" => "x64",
            "aarch64" => "aarch64",
            "x86" => "x32",
            _ => "",
        };
        if osn.is_empty() || arch.is_empty() {
            return Err(Error::new(format!(
                "unsupported platform {}/{}",
                std::env::consts::OS,
                std::env::consts::ARCH
            )));
        }
        let u = format!(
            "{}/v3/binary/latest/{}/ga/{}/{}/jre/hotspot/normal/eclipse",
            ADOPTIUM_URL, major, osn, arch
        );
        let archive = with_suffix(dir, ".download");
        let _ = fs::remove_file(&archive);
        http::fetch(&u, &archive, 0, "")?;
        let tmp = with_suffix(dir, ".tmp");
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(&tmp)?;
        let mut magic = [0u8; 2];
        {
            let mut f = fs::File::open(&archive)?;
            let _ = f.read_exact(&mut magic);
        }
        let res = if &magic == b"PK" {
            util::extract_zip(&archive, &tmp)
        } else if magic == [0x1f, 0x8b] {
            util::extract_targz(&archive, &tmp)
        } else {
            Err(Error::new("unknown archive format"))
        };
        let _ = fs::remove_file(&archive);
        if let Err(e) = res {
            let _ = fs::remove_dir_all(&tmp);
            return Err(e);
        }
        let _ = fs::remove_dir_all(dir);
        fs::rename(&tmp, dir)?;
        Ok(())
    }
}

fn with_suffix(p: &Path, suffix: &str) -> PathBuf {
    let mut s = p.as_os_str().to_os_string();
    s.push(suffix);
    PathBuf::from(s)
}

/// Look for `bin/java` (or `bin/java.exe`) anywhere under `dir`.
pub fn find_java(dir: &Path) -> Option<PathBuf> {
    let rd = fs::read_dir(dir).ok()?;
    let mut subdirs = Vec::new();
    for e in rd.flatten() {
        let p = e.path();
        let ft = match e.file_type() {
            Ok(f) => f,
            Err(_) => continue,
        };
        if ft.is_dir() {
            subdirs.push(p);
        } else if ft.is_file() {
            let s = p.to_string_lossy().replace('\\', "/");
            if s.ends_with("/bin/java") || s.ends_with("/bin/java.exe") {
                return Some(p);
            }
        }
    }
    for d in subdirs {
        if let Some(p) = find_java(&d) {
            return Some(p);
        }
    }
    None
}
