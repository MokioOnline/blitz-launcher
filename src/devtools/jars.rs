//! Comparing two builds of a mod jar, to decide what can be applied to a running game.

use std::collections::BTreeMap;
use std::fs::File;
use std::io::Read;
use std::path::Path;

use crate::util::{Error, Result};

/// Entry name -> CRC-32 of its contents (which is all a rebuild comparison needs).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Index {
    pub classes: BTreeMap<String, u32>,
    pub resources: BTreeMap<String, u32>,
}

pub fn index(jar: &Path) -> Result<Index> {
    let f = File::open(jar).map_err(|e| Error::new(format!("could not open {}: {}", jar.display(), e)))?;
    let mut z = zip::ZipArchive::new(f).map_err(|e| Error::new(format!("{} is not a valid jar: {}", jar.display(), e)))?;
    let mut out = Index::default();
    for i in 0..z.len() {
        let e = z.by_index(i).map_err(|e| Error::new(e.to_string()))?;
        if e.is_dir() {
            continue;
        }
        let name = e.name().to_string();
        if name.ends_with(".class") {
            out.classes.insert(name, e.crc32());
        } else if name != "META-INF/MANIFEST.MF" && !name.starts_with("META-INF/") || name.starts_with("META-INF/services/") {
            out.resources.insert(name, e.crc32());
        }
    }
    Ok(out)
}

pub fn read_entry(jar: &Path, name: &str) -> Result<Vec<u8>> {
    let f = File::open(jar)?;
    let mut z = zip::ZipArchive::new(f).map_err(|e| Error::new(e.to_string()))?;
    let mut e = z.by_name(name).map_err(|e| Error::new(e.to_string()))?;
    let mut b = Vec::with_capacity(e.size() as usize);
    e.read_to_end(&mut b)?;
    Ok(b)
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Diff {
    /// Classes in both builds whose code differs: these can be hot-swapped.
    pub changed: Vec<String>,
    pub added: Vec<String>,
    pub removed: Vec<String>,
    pub resources_changed: Vec<String>,
}

impl Diff {
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn is_empty(&self) -> bool {
        self.changed.is_empty() && self.added.is_empty() && self.removed.is_empty() && self.resources_changed.is_empty()
    }
}

pub fn diff(old: &Index, new: &Index) -> Diff {
    let mut d = Diff::default();
    for (k, v) in &new.classes {
        match old.classes.get(k) {
            Some(o) if o != v => d.changed.push(k.clone()),
            None => d.added.push(k.clone()),
            _ => {}
        }
    }
    for k in old.classes.keys() {
        if !new.classes.contains_key(k) {
            d.removed.push(k.clone());
        }
    }
    for (k, v) in &new.resources {
        if old.resources.get(k) != Some(v) {
            d.resources_changed.push(k.clone());
        }
    }
    for k in old.resources.keys() {
        if !new.resources.contains_key(k) {
            d.resources_changed.push(k.clone());
        }
    }
    d
}

/// The newest jar matching `pattern` (a path, relative to `dir` unless absolute, whose last part
/// may contain `*`). Source, javadoc and dev jars are not the thing the game loads.
pub fn find_jar(dir: &Path, pattern: &str) -> Option<std::path::PathBuf> {
    let p = Path::new(pattern);
    let full = if p.is_absolute() { p.to_path_buf() } else { dir.join(p) };
    let name = full.file_name()?.to_string_lossy().to_string();
    let parent = full.parent()?;
    if !name.contains('*') {
        return full.is_file().then_some(full);
    }
    let mut best: Option<(std::time::SystemTime, std::path::PathBuf)> = None;
    for e in std::fs::read_dir(parent).ok()?.flatten() {
        let n = e.file_name().to_string_lossy().to_string();
        if !glob(&name, &n) || !n.ends_with(".jar") {
            continue;
        }
        if ["-sources.jar", "-javadoc.jar", "-dev.jar"].iter().any(|s| n.ends_with(s)) {
            continue;
        }
        let t = e.metadata().and_then(|m| m.modified()).unwrap_or(std::time::UNIX_EPOCH);
        if best.as_ref().map(|(bt, _)| t > *bt).unwrap_or(true) {
            best = Some((t, e.path()));
        }
    }
    best.map(|(_, p)| p)
}

/// `*` matches any run of characters; everything else must match exactly.
pub fn glob(pattern: &str, text: &str) -> bool {
    let parts: Vec<&str> = pattern.split('*').collect();
    if parts.len() == 1 {
        return pattern == text;
    }
    let mut rest = text;
    for (i, part) in parts.iter().enumerate() {
        if i == 0 {
            match rest.strip_prefix(part) {
                Some(r) => rest = r,
                None => return false,
            }
        } else if i == parts.len() - 1 {
            return rest.ends_with(part) && rest.len() >= part.len();
        } else {
            match rest.find(part) {
                Some(at) => rest = &rest[at + part.len()..],
                None => return false,
            }
        }
    }
    true
}

#[cfg(test)]
pub fn make_jar(path: &Path, entries: &[(&str, &[u8])]) {
    use std::io::Write;
    let f = File::create(path).unwrap();
    let mut z = zip::ZipWriter::new(f);
    let o = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    for (n, b) in entries {
        z.start_file(*n, o).unwrap();
        z.write_all(b).unwrap();
    }
    z.finish().unwrap();
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(tag: &str) -> std::path::PathBuf {
        let p = std::env::temp_dir().join(format!("blitz-jars-{}-{}-{}", tag, std::process::id(), crate::app::now_ms()));
        std::fs::create_dir_all(&p).unwrap();
        p
    }

    #[test]
    fn glob_matches_the_last_segment_pattern() {
        assert!(glob("*.jar", "mod-1.0.jar"));
        assert!(glob("mod-*.jar", "mod-1.0.jar"));
        assert!(!glob("mod-*.jar", "other-1.0.jar"));
        assert!(glob("exact.jar", "exact.jar"));
        assert!(!glob("exact.jar", "exact2.jar"));
        assert!(glob("a*b*c", "aXXbYYc"));
        assert!(!glob("a*b*c", "aXXbYY"));
    }

    #[test]
    fn diff_sorts_changes_into_what_can_and_cannot_be_swapped() {
        let d = tmp("diff");
        make_jar(&d.join("a.jar"), &[("A.class", b"1"), ("B.class", b"1"), ("gone/C.class", b"1"), ("lang/en.json", b"{}"), ("META-INF/MANIFEST.MF", b"x")]);
        make_jar(
            &d.join("b.jar"),
            &[("A.class", b"2"), ("B.class", b"1"), ("New.class", b"1"), ("lang/en.json", b"{\"a\":1}"), ("META-INF/MANIFEST.MF", b"different")],
        );
        let (a, b) = (index(&d.join("a.jar")).unwrap(), index(&d.join("b.jar")).unwrap());
        let df = diff(&a, &b);
        assert_eq!(df.changed, vec!["A.class"]);
        assert_eq!(df.added, vec!["New.class"]);
        assert_eq!(df.removed, vec!["gone/C.class"]);
        assert_eq!(df.resources_changed, vec!["lang/en.json"]);
        // an identical rebuild is no change, whatever the manifest says
        assert!(diff(&a, &a).is_empty());
        assert_eq!(read_entry(&d.join("b.jar"), "A.class").unwrap(), b"2");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn find_jar_takes_the_newest_real_jar() {
        let d = tmp("find");
        let libs = d.join("build/libs");
        std::fs::create_dir_all(&libs).unwrap();
        make_jar(&libs.join("mod-1.0-sources.jar"), &[("x", b"1")]);
        make_jar(&libs.join("mod-1.0.jar"), &[("x", b"1")]);
        assert_eq!(find_jar(&d, "build/libs/*.jar").unwrap().file_name().unwrap(), "mod-1.0.jar");
        assert!(find_jar(&d, "build/nothing/*.jar").is_none());
        assert!(find_jar(&d, "build/libs/mod-1.0.jar").is_some());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_file_that_is_not_a_jar_is_an_error() {
        let d = tmp("bad");
        std::fs::write(d.join("x.jar"), b"not a zip").unwrap();
        assert!(index(&d.join("x.jar")).is_err());
        assert!(index(&d.join("missing.jar")).is_err());
        let _ = std::fs::remove_dir_all(&d);
    }
}
