//! Embeds the Blitz Client mod jar into the launcher when one is available.
//!
//! The release workflow builds the mod first and puts the jar in `blitz-client-dist/`; it is then
//! compiled into the launcher, so pressing Play never depends on a separate download. Ordinary
//! development builds have no jar there and embed an empty file instead (the launcher then falls
//! back to downloading the released jar, or to a `blitz-client.jar` in the Blitz folder).
//! After dropping a jar in locally, `touch build.rs` to make cargo notice.

use std::env;
use std::fs;
use std::path::PathBuf;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-env-changed=BLITZ_CLIENT_JAR");
    let out = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR")).join("blitz-client.jar");
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Ok(p) = env::var("BLITZ_CLIENT_JAR") {
        candidates.push(PathBuf::from(p));
    }
    candidates.push(PathBuf::from("blitz-client-dist/blitz-client.jar"));
    for p in candidates {
        if p.is_file() {
            println!("cargo:rerun-if-changed={}", p.display());
            if fs::copy(&p, &out).is_ok() {
                return;
            }
        }
    }
    fs::write(&out, b"").expect("write empty client jar");
}
