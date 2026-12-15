//! Running a project's build command and mirroring pack folders into a game.

use std::fs;
use std::io::{BufRead, BufReader, Read};
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use crate::util::{Error, Result};

/// What most Fabric, Quilt, Forge and NeoForge projects use.
pub fn default_build_cmd() -> &'static str {
    if cfg!(windows) {
        "gradlew.bat build"
    } else {
        "sh gradlew build"
    }
}

#[cfg(windows)]
fn hide(cmd: &mut Command) {
    use std::os::windows::process::CommandExt;
    cmd.creation_flags(0x08000000);
}
#[cfg(not(windows))]
fn hide(_cmd: &mut Command) {}

/// Run `cmd` through the system shell in `dir`, passing every output line to `on_line`.
/// Returns whether it succeeded. Gives up (and stops it) after `limit`.
pub fn run(dir: &Path, cmd: &str, limit: Duration, mut on_line: impl FnMut(&str)) -> Result<bool> {
    let mut c = if cfg!(windows) {
        let mut c = Command::new("cmd");
        c.arg("/C").arg(cmd);
        c
    } else {
        let mut c = Command::new("sh");
        c.arg("-c").arg(cmd);
        c
    };
    c.current_dir(dir).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    hide(&mut c);
    let mut child = c.spawn().map_err(|e| Error::new(format!("could not run the build command: {}", e)))?;
    let (tx, rx) = mpsc::channel::<String>();
    fn pipe<R: Read + Send + 'static>(r: R, tx: mpsc::Sender<String>) {
        std::thread::spawn(move || {
            for l in BufReader::new(r).lines().map_while(|l| l.ok()) {
                if tx.send(l).is_err() {
                    return;
                }
            }
        });
    }
    if let Some(o) = child.stdout.take() {
        pipe(o, tx.clone());
    }
    if let Some(e) = child.stderr.take() {
        pipe(e, tx.clone());
    }
    drop(tx);
    let t0 = Instant::now();
    loop {
        match rx.recv_timeout(Duration::from_millis(100)) {
            Ok(l) => on_line(&l),
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
        if t0.elapsed() > limit {
            let _ = child.kill();
            let _ = child.wait();
            return Err(Error::new("the build took too long and was stopped"));
        }
    }
    let st = child.wait()?;
    Ok(st.success())
}

/// Make `dst` match `src`: copy new and changed files, delete files that are gone. Returns how many
/// files were touched. Dot-folders such as `.git` are left out.
pub fn mirror(src: &Path, dst: &Path) -> Result<usize> {
    fn files(root: &Path, dir: &Path, out: &mut Vec<std::path::PathBuf>) {
        let Ok(rd) = fs::read_dir(dir) else { return };
        for e in rd.flatten() {
            let p = e.path();
            let name = e.file_name().to_string_lossy().to_string();
            if name.starts_with('.') {
                continue;
            }
            match e.file_type() {
                Ok(t) if t.is_dir() => files(root, &p, out),
                Ok(t) if t.is_file() => out.push(p.strip_prefix(root).unwrap().to_path_buf()),
                _ => {}
            }
        }
    }
    fs::create_dir_all(dst)?;
    let (mut from, mut have) = (Vec::new(), Vec::new());
    files(src, src, &mut from);
    files(dst, dst, &mut have);
    let mut n = 0;
    for rel in &from {
        let (a, b) = (src.join(rel), dst.join(rel));
        let same = match (fs::metadata(&a), fs::metadata(&b)) {
            (Ok(x), Ok(y)) => x.len() == y.len() && x.modified().ok() == y.modified().ok(),
            _ => false,
        };
        if !same {
            if let Some(d) = b.parent() {
                fs::create_dir_all(d)?;
            }
            fs::copy(&a, &b)?;
            // keep the time, so an unchanged file is recognised next time
            if let Ok(t) = fs::metadata(&a).and_then(|m| m.modified()) {
                if let Ok(f) = fs::OpenOptions::new().write(true).open(&b) {
                    let _ = f.set_modified(t);
                }
            }
            n += 1;
        }
    }
    for rel in have {
        if !from.contains(&rel) {
            let _ = fs::remove_file(dst.join(&rel));
            n += 1;
        }
    }
    Ok(n)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(tag: &str) -> std::path::PathBuf {
        let p = std::env::temp_dir().join(format!("blitz-run-{}-{}-{}", tag, std::process::id(), crate::app::now_ms()));
        fs::create_dir_all(&p).unwrap();
        p
    }

    #[test]
    #[cfg(unix)]
    fn a_build_command_runs_in_the_project_and_its_output_is_captured() {
        let d = tmp("ok");
        fs::write(d.join("marker"), "x").unwrap();
        let mut lines = Vec::new();
        let ok = run(&d, "ls marker; echo done; echo oops 1>&2", Duration::from_secs(20), |l| lines.push(l.to_string())).unwrap();
        assert!(ok);
        assert!(lines.contains(&"marker".to_string()) && lines.contains(&"done".to_string()) && lines.contains(&"oops".to_string()), "{lines:?}");
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    #[cfg(unix)]
    fn a_failing_build_is_reported_as_failed_not_as_an_error() {
        let d = tmp("fail");
        let mut lines = Vec::new();
        let ok = run(&d, "echo compiling; echo 'error: boom' 1>&2; exit 3", Duration::from_secs(20), |l| lines.push(l.to_string())).unwrap();
        assert!(!ok);
        assert!(lines.iter().any(|l| l.contains("boom")));
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    #[cfg(unix)]
    fn a_runaway_build_is_stopped() {
        let d = tmp("slow");
        let t = Instant::now();
        let e = run(&d, "sleep 30", Duration::from_millis(600), |_| {}).unwrap_err().to_string();
        assert!(e.contains("too long"), "{e}");
        assert!(t.elapsed() < Duration::from_secs(10));
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn mirror_copies_updates_and_removes() {
        let (s, d) = (tmp("ms"), tmp("md"));
        fs::create_dir_all(s.join("assets/x")).unwrap();
        fs::write(s.join("pack.mcmeta"), "{}").unwrap();
        fs::write(s.join("assets/x/a.png"), "1").unwrap();
        fs::create_dir_all(s.join(".git")).unwrap();
        fs::write(s.join(".git/config"), "ignored").unwrap();
        assert_eq!(mirror(&s, &d).unwrap(), 2);
        assert!(d.join("assets/x/a.png").is_file() && !d.join(".git").exists());
        // nothing changed: nothing copied
        assert_eq!(mirror(&s, &d).unwrap(), 0);
        // a save
        fs::write(s.join("assets/x/a.png"), "22").unwrap();
        assert_eq!(mirror(&s, &d).unwrap(), 1);
        assert_eq!(fs::read_to_string(d.join("assets/x/a.png")).unwrap(), "22");
        // a delete
        fs::remove_file(s.join("assets/x/a.png")).unwrap();
        assert_eq!(mirror(&s, &d).unwrap(), 1);
        assert!(!d.join("assets/x/a.png").exists());
        let _ = fs::remove_dir_all(&s);
        let _ = fs::remove_dir_all(&d);
    }
}
