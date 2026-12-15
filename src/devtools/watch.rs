//! Noticing that a project's files were saved. Plain polling, so it works the same everywhere
//! and needs no extra libraries; a project is small and a scan takes a few milliseconds.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

/// path -> (size, modified time in ns)
pub type TreeSnap = BTreeMap<PathBuf, (u64, i128)>;

/// Folders that only ever hold build output or tooling state, never something to react to.
const SKIP_DIRS: &[&str] = &["build", ".gradle", ".git", "node_modules", "out", "run", ".idea", ".vscode", "target", "__pycache__"];

fn stamp(m: &fs::Metadata) -> (u64, i128) {
    let t = m.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map(|d| d.as_nanos() as i128).unwrap_or(0);
    (m.len(), t)
}

fn walk(dir: &Path, depth: usize, out: &mut TreeSnap) {
    if depth > 16 {
        return;
    }
    let Ok(rd) = fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let path = e.path();
        let Ok(ft) = e.file_type() else { continue };
        if ft.is_symlink() {
            continue;
        }
        if ft.is_dir() {
            let name = e.file_name().to_string_lossy().to_string();
            if SKIP_DIRS.contains(&name.as_str()) {
                continue;
            }
            walk(&path, depth + 1, out);
        } else if let Ok(m) = e.metadata() {
            out.insert(path, stamp(&m));
        }
    }
}

/// The state of every watched file. `include` entries are relative to `root`; a folder is
/// watched in full, `"."` means the whole project.
pub fn snapshot(root: &Path, include: &[String]) -> TreeSnap {
    let mut out = TreeSnap::new();
    for inc in include {
        let p = if inc == "." { root.to_path_buf() } else { root.join(inc) };
        match fs::metadata(&p) {
            Ok(m) if m.is_dir() => walk(&p, 0, &mut out),
            Ok(m) => {
                out.insert(p, stamp(&m));
            }
            Err(_) => {}
        }
    }
    out
}

/// Files that were added, removed or saved between two snapshots.
#[cfg_attr(not(test), allow(dead_code))]
pub fn changed(old: &TreeSnap, new: &TreeSnap) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = new.iter().filter(|(k, s)| old.get(*k) != Some(*s)).map(|(k, _)| k.clone()).collect();
    v.extend(old.keys().filter(|k| !new.contains_key(*k)).cloned());
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(tag: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!("blitz-watch-{}-{}-{}", tag, std::process::id(), crate::app::now_ms()));
        fs::create_dir_all(&p).unwrap();
        p
    }

    #[test]
    fn saving_adding_and_deleting_files_are_all_noticed() {
        let d = tmp("w");
        fs::create_dir_all(d.join("src/main")).unwrap();
        fs::write(d.join("src/main/A.java"), "1").unwrap();
        fs::write(d.join("build.gradle"), "x").unwrap();
        let inc = vec!["src".to_string(), "build.gradle".to_string()];
        let s0 = snapshot(&d, &inc);
        assert_eq!(s0.len(), 2);
        assert!(changed(&s0, &snapshot(&d, &inc)).is_empty(), "nothing changed yet");

        fs::write(d.join("src/main/A.java"), "22").unwrap(); // a save (the size changes, so this is reliable on any clock)
        let s1 = snapshot(&d, &inc);
        assert_eq!(changed(&s0, &s1).len(), 1);

        fs::write(d.join("src/main/B.java"), "n").unwrap();
        let s2 = snapshot(&d, &inc);
        assert_eq!(changed(&s1, &s2), vec![d.join("src/main/B.java")]);

        fs::remove_file(d.join("src/main/B.java")).unwrap();
        assert_eq!(changed(&s2, &snapshot(&d, &inc)), vec![d.join("src/main/B.java")]);
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn build_output_and_tooling_folders_are_ignored() {
        let d = tmp("skip");
        for dir in ["build/libs", ".gradle/x", ".git/objects", "src"] {
            fs::create_dir_all(d.join(dir)).unwrap();
            fs::write(d.join(dir).join("f"), "1").unwrap();
        }
        let s = snapshot(&d, &[".".to_string()]);
        let names: Vec<String> = s.keys().map(|p| p.strip_prefix(&d).unwrap().to_string_lossy().replace('\\', "/")).collect();
        assert_eq!(names, vec!["src/f"], "{names:?}");
        // a build finishing must never look like a source edit (that would loop forever)
        fs::write(d.join("build/libs/new.jar"), "j").unwrap();
        assert_eq!(snapshot(&d, &[".".to_string()]), s);
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn a_missing_watch_path_is_fine() {
        let d = tmp("none");
        assert!(snapshot(&d, &["nothing".to_string()]).is_empty());
        let _ = fs::remove_dir_all(&d);
    }
}
