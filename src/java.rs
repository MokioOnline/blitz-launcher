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
    /// `launcher_wide`: false for the Blitz Client, which never uses the Java path from the Launcher settings.
    pub fn resolve_java(&self, major: u32, run: &Run, launcher_wide: bool) -> Result<String> {
        let custom = if launcher_wide { self.settings().java_path } else { String::new() };
        if !custom.is_empty() {
            check_java(&custom)?;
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
                let p = p.to_string_lossy().to_string();
                if check_java(&p).is_ok() {
                    return Ok(p);
                }
                // a broken copy (an interrupted download, a wrong build): fetch it again
                let _ = fs::remove_dir_all(&dir);
            }
            run.set_phase(&format!("Downloading Java {} (one time)", m), 0);
            if let Err(e) = self.download_java(m, &dir) {
                last = e.to_string();
                continue;
            }
            if let Some(p) = find_java(&dir) {
                let p = p.to_string_lossy().to_string();
                match check_java(&p) {
                    Ok(()) => return Ok(p),
                    Err(e) => {
                        last = e.to_string();
                        continue;
                    }
                }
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

/// Start `java -version` once, so a Java that cannot run here is reported with the real reason
/// instead of the game failing later. Also makes sure the program is marked executable.
fn check_java(path: &str) -> Result<()> {
    util::set_mode_exec(Path::new(path));
    let mut cmd = std::process::Command::new(path);
    cmd.arg("-version").stdin(std::process::Stdio::null());
    crate::launch::hide_window(&mut cmd);
    let out = cmd.output().map_err(|e| {
        Error::new(format!(
            "Java ({}) cannot be started on this computer: {}. If you set a Java path in Settings, check it; otherwise clear it so Blitz downloads the right one",
            path, e
        ))
    })?;
    if out.status.success() {
        return Ok(());
    }
    let msg = String::from_utf8_lossy(&out.stderr);
    let msg: String = msg.lines().filter(|l| !l.trim().is_empty()).take(3).collect::<Vec<_>>().join(" ");
    Err(Error::new(format!("Java ({}) started but stopped right away: {}", path, if msg.is_empty() { "no message".into() } else { msg })))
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

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    fn fake_java(tag: &str, body: &str, mode: u32) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("blitz-java-test-{}-{}", tag, std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("bin")).unwrap();
        let p = dir.join("bin").join("java");
        fs::write(&p, body).unwrap();
        fs::set_permissions(&p, fs::Permissions::from_mode(mode)).unwrap();
        p
    }

    #[test]
    fn a_working_java_passes_even_without_the_executable_bit() {
        // archives that lost the executable bit are repaired before the check
        let p = fake_java("ok", "#!/bin/sh\necho 'openjdk version \"21\"' >&2\nexit 0\n", 0o644);
        assert!(check_java(&p.to_string_lossy()).is_ok());
    }

    #[test]
    fn a_java_that_stops_is_reported_with_its_own_message() {
        let p = fake_java("bad", "#!/bin/sh\necho 'error while loading shared libraries: libz.so.1' >&2\nexit 127\n", 0o755);
        let e = check_java(&p.to_string_lossy()).unwrap_err().to_string();
        assert!(e.contains("libz.so.1"), "{e}");
        assert!(check_java("/definitely/not/here/java").is_err());
    }
}
