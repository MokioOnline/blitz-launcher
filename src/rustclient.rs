//! Stevenarella: a Minecraft-compatible client written in Rust, offered as a game type.
//!
//! It has no prebuilt downloads (its CI artifacts need a GitHub login), so the launcher fetches
//! the source and builds it the first time an instance of this type is prepared. If Rust is not
//! installed, the launcher installs its own private copy (no admin rights, nothing added to PATH).
//! The C compiler and libraries the build links against are installed by `builddeps`, so pressing
//! Play is the whole setup.
//! It does not use Mojang's game files or Java. It joins servers; there is no singleplayer, and it
//! cannot sign in with a Microsoft account, so it works with offline-mode servers only.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;

use crate::app::{App, Instance, LoaderVer, Run};
use crate::http;
use crate::util::{Error, Result};

pub const LOADER: &str = "stevenarella";
pub const SOURCE_URL: &str = "https://codeload.github.com/iceiix/stevenarella/tar.gz/refs/heads/master";

/// Every Minecraft version Stevenarella can speak, newest first (names as the client accepts them).
pub const VERSIONS: [&str; 28] = [
    "1.18.2", "1.18.1", "1.17.1", "1.16.5", "1.16.4", "1.16.3", "1.16.2", "1.16.1", "1.16", "1.15.2", "1.15.1",
    "1.14.4", "1.14.3", "1.14.2", "1.14.1", "1.14", "19w02a", "18w50a", "1.13.2", "1.12.2", "1.11.2", "1.11",
    "1.10.2", "1.9.2", "1.9", "15w39c", "1.8.9", "1.7.10",
];

pub fn is_rust_client(loader: &str) -> bool {
    loader == LOADER
}

pub fn games() -> Vec<String> {
    VERSIONS.iter().map(|s| s.to_string()).collect()
}

pub fn versions() -> Vec<LoaderVer> {
    vec![LoaderVer { id: "master".into(), label: "Latest (built from source)".into(), stable: true, recommended: true }]
}

fn exe_name() -> &'static str {
    if cfg!(windows) {
        "stevenarella.exe"
    } else {
        "stevenarella"
    }
}

/// `cargo` from PATH, or from the default rustup location.
fn find_tool(name: &str) -> Option<PathBuf> {
    let exe = if cfg!(windows) { format!("{}.exe", name) } else { name.to_string() };
    if let Some(paths) = std::env::var_os("PATH") {
        for d in std::env::split_paths(&paths) {
            let p = d.join(&exe);
            if p.is_file() {
                return Some(p);
            }
        }
    }
    let p = dirs::home_dir()?.join(".cargo").join("bin").join(&exe);
    p.is_file().then_some(p)
}


/// The rustup target triple of this machine, if the official installer supports it.
fn host_triple() -> Option<&'static str> {
    if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
        Some("x86_64-unknown-linux-gnu")
    } else if cfg!(all(target_os = "linux", target_arch = "aarch64")) {
        Some("aarch64-unknown-linux-gnu")
    } else if cfg!(all(target_os = "macos", target_arch = "x86_64")) {
        Some("x86_64-apple-darwin")
    } else if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        Some("aarch64-apple-darwin")
    } else if cfg!(all(target_os = "windows", target_arch = "x86_64")) {
        Some("x86_64-pc-windows-msvc")
    } else {
        None
    }
}

/// Counts the crates in a Cargo.lock (used as the total for the progress bar).
fn count_packages(lock: &Path) -> usize {
    fs::read_to_string(lock)
        .map(|t| t.lines().filter(|l| l.trim() == "[[package]]").count())
        .unwrap_or(0)
}

fn unpack_source(archive: &Path, dest: &Path) -> Result<()> {
    let tmp = dest.with_extension("unpack");
    let _ = fs::remove_dir_all(&tmp);
    fs::create_dir_all(&tmp)?;
    let f = fs::File::open(archive)?;
    tar::Archive::new(flate2::read::GzDecoder::new(f)).unpack(&tmp)?; // refuses paths that escape `tmp`
    // the tarball holds one folder (stevenarella-master)
    let inner = fs::read_dir(&tmp)?
        .flatten()
        .map(|e| e.path())
        .find(|p| p.is_dir())
        .ok_or_else(|| Error::new("the Stevenarella download was empty"))?;
    let _ = fs::remove_dir_all(dest);
    fs::rename(inner, dest)?;
    let _ = fs::remove_dir_all(&tmp);
    Ok(())
}

/// Logs cargo's output and moves the progress bar for every crate it starts compiling.
fn pipe_build<R: std::io::Read>(r: R, run: &Run) -> Vec<String> {
    use std::io::{BufRead, BufReader};
    let mut tail: Vec<String> = Vec::new();
    for line in BufReader::new(r).lines().map_while(|l| l.ok()) {
        run.log_line(&line);
        let t = line.trim_start();
        if let Some(rest) = t.strip_prefix("Compiling ") {
            let name = rest.split_whitespace().next().unwrap_or("");
            let mut st = run.inner.lock().unwrap();
            st.done += 1;
            if st.total > 0 && st.done > st.total {
                st.total = st.done;
            }
            st.phase = format!("Building Stevenarella: {} (first time only)", name);
        }
        tail.push(line);
        if tail.len() > 6 {
            tail.remove(0);
        }
    }
    tail
}

impl App {
    fn rust_dir(&self) -> PathBuf {
        self.shared.join("stevenarella")
    }

    fn toolchain_dir(&self) -> PathBuf {
        self.shared.join("rust-toolchain")
    }

    /// The private rustup/cargo homes the launcher installs Rust into.
    fn private_cargo(&self) -> PathBuf {
        let exe = if cfg!(windows) { "cargo.exe" } else { "cargo" };
        self.toolchain_dir().join("cargo").join("bin").join(exe)
    }

    /// Finds `cargo`, or installs a private Rust toolchain. Returns (cargo, env to run it with).
    fn ensure_cargo(&self, run: &Run) -> Result<(PathBuf, Vec<(String, String)>)> {
        let tc = self.toolchain_dir();
        let private_env = vec![
            ("RUSTUP_HOME".to_string(), tc.join("rustup").to_string_lossy().to_string()),
            ("CARGO_HOME".to_string(), tc.join("cargo").to_string_lossy().to_string()),
        ];
        let mine = self.private_cargo();
        if mine.is_file() {
            return Ok((mine, private_env));
        }
        if let Some(c) = find_tool("cargo") {
            return Ok((c, Vec::new()));
        }
        let triple = host_triple()
            .ok_or_else(|| Error::new("Rust can't be installed automatically on this system. Install it from https://rustup.rs, then press Play again."))?;
        run.set_phase("Installing Rust (first time only)", 0);
        run.log_line("[launcher] Rust was not found; installing a private copy for Stevenarella");
        let exe = if cfg!(windows) { "rustup-init.exe" } else { "rustup-init" };
        let url = format!("https://static.rust-lang.org/rustup/dist/{}/{}", triple, exe);
        let init = tc.join(exe);
        let _ = fs::remove_file(&init);
        http::fetch(&url, &init, 0, "")
            .map_err(|e| Error::new(format!("could not download the Rust installer: {}", e)))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&init, fs::Permissions::from_mode(0o755))?;
        }
        let mut cmd = Command::new(&init);
        cmd.args(["-y", "--profile", "minimal", "--default-toolchain", "stable", "--no-modify-path"]);
        for (k, v) in &private_env {
            cmd.env(k, v);
        }
        cmd.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
        let mut child = cmd.spawn().map_err(|e| Error::new(format!("could not start the Rust installer: {}", e)))?;
        let out = child.stdout.take();
        let err = child.stderr.take();
        let status = std::thread::scope(|sc| {
            let mut hs = Vec::new();
            if let Some(o) = out {
                hs.push(sc.spawn(move || crate::forge::pipe_lines(o, run)));
            }
            if let Some(e) = err {
                hs.push(sc.spawn(move || crate::forge::pipe_lines(e, run)));
            }
            let st = child.wait();
            for h in hs {
                let _ = h.join();
            }
            st
        })?;
        let _ = fs::remove_file(&init);
        if !status.success() || !mine.is_file() {
            return Err(Error::new("installing Rust failed (see the console). Check your connection and press Play again."));
        }
        Ok((mine, private_env))
    }

    pub fn rust_binary(&self) -> PathBuf {
        self.rust_dir().join("src").join("target").join("release").join(exe_name())
    }

    /// Makes sure the client is built. Returns the path of the program.
    pub fn prepare_rust(&self, run: &Run) -> Result<PathBuf> {
        let bin = self.rust_binary();
        if bin.is_file() {
            return Ok(bin);
        }
        let build_env = crate::builddeps::ensure(run, &self.shared)?;
        let (cargo, tool_env) = self.ensure_cargo(run)?;
        let dir = self.rust_dir();
        let src = dir.join("src");
        if !src.join("Cargo.toml").is_file() {
            run.set_phase("Downloading Stevenarella", 0);
            let tgz = dir.join("source.tar.gz");
            let _ = fs::remove_file(&tgz);
            http::fetch(SOURCE_URL, &tgz, 0, "")
                .map_err(|e| Error::new(format!("could not download Stevenarella: {}", e)))?;
            unpack_source(&tgz, &src).map_err(|e| Error::new(format!("could not unpack Stevenarella: {}", e)))?;
            let _ = fs::remove_file(&tgz);
        }

        let total = count_packages(&src.join("Cargo.lock"));
        run.set_phase("Building Stevenarella (first time only, a few minutes)", total);
        run.log_line("[launcher] Building Stevenarella with cargo");
        let mut cmd = Command::new(&cargo);
        cmd.args(["build", "--release", "--locked"])
            .current_dir(&src)
            // cargo's built-in git support is used, so the system does not need git
            .env("CARGO_NET_GIT_FETCH_WITH_CLI", "false")
            .env("CARGO_TERM_COLOR", "never")
            // FreeType (a dependency) is built with cmake; cmake 4 refuses its old version line
            // unless told to accept it
            .env("CMAKE_POLICY_VERSION_MINIMUM", "3.5")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        for (k, v) in &tool_env {
            cmd.env(k, v);
        }
        build_env.apply(&mut cmd);
        {
            // a private toolchain's rustc lives next to cargo; private build tools go last, so
            // they only fill in for what the system does not have
            let mut paths: Vec<PathBuf> = Vec::new();
            if let Some(dir) = cargo.parent() {
                paths.push(dir.to_path_buf());
            }
            if let Some(old) = std::env::var_os("PATH") {
                paths.extend(std::env::split_paths(&old));
            }
            paths.extend(build_env.path.iter().cloned());
            if let Ok(joined) = std::env::join_paths(paths) {
                cmd.env("PATH", joined);
            }
        }
        let mut child = cmd.spawn().map_err(|e| Error::new(format!("could not start cargo: {}", e)))?;
        let out = child.stdout.take();
        let err = child.stderr.take();
        let mut last: Vec<String> = Vec::new();
        let status = std::thread::scope(|sc| {
            let mut hs = Vec::new();
            if let Some(o) = out {
                hs.push(sc.spawn(move || pipe_build(o, run)));
            }
            if let Some(e) = err {
                hs.push(sc.spawn(move || pipe_build(e, run)));
            }
            let st = child.wait();
            for h in hs {
                if let Ok(v) = h.join() {
                    last.extend(v);
                }
            }
            st
        })?;
        if !status.success() || !bin.is_file() {
            let hint = last.iter().rev().find(|l| !l.trim().is_empty()).cloned().unwrap_or_default();
            return Err(Error::new(format!(
                "building Stevenarella failed (see the console). If a library is missing, run: {}. {}",
                crate::builddeps::manual_hint(),
                hint
            )));
        }
        Ok(bin)
    }

    pub fn set_server(&self, id: &str, server: &str) -> Result<()> {
        let mut inst = self.load_instance(id)?;
        let s = server.trim();
        if s.len() > 200 || s.chars().any(|c| c.is_whitespace() || c.is_control()) {
            return Err(Error::new("The server address must be one word, like play.example.com:25565."));
        }
        inst.server = s.to_string();
        self.save_instance(&inst)
    }

    /// The program and arguments that start the client for this instance.
    pub fn rust_args(&self, inst: &Instance, player: &str) -> Vec<String> {
        let mut a = vec!["-p".to_string(), inst.mc.clone(), "-u".to_string(), player.to_string()];
        if !inst.server.is_empty() {
            a.push("-s".into());
            a.push(inst.server.clone());
        }
        a
    }

    /// Build (if needed) and optionally start. Runs on the job thread.
    pub fn run_rust_job(self: &Arc<Self>, inst: &Instance, run: &Arc<Run>, play: bool) {
        let bin = match self.prepare_rust(run) {
            Ok(b) => b,
            Err(e) => {
                run.fail(&e);
                return;
            }
        };
        if !play {
            run.log_line("[launcher] Ready to play.");
            let mut r = run.inner.lock().unwrap();
            r.state = "idle".into();
            r.phase = String::new();
            return;
        }
        let acct = match self.fresh_account() {
            Ok(a) => a,
            Err(e) => {
                run.fail(&e);
                return;
            }
        };
        let gd = self.game_dir(&inst.id);
        let prep = (|| -> Result<()> {
            fs::create_dir_all(&gd)?;
            // a conf.cfg here makes the client keep its files in this folder, not in a shared one
            let conf = gd.join("conf.cfg");
            if !conf.exists() {
                fs::write(&conf, "")?;
            }
            Ok(())
        })();
        if let Err(e) = prep {
            run.fail(&e);
            return;
        }
        let mut cmd = Command::new(&bin);
        cmd.args(self.rust_args(inst, &acct.name)).current_dir(&gd);
        if let Err(e) = self.spawn_game(cmd, inst, run, &format!("Stevenarella (Minecraft {})", inst.mc)) {
            run.fail(&e);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_list() {
        let g = games();
        assert_eq!(g.len(), 28);
        assert_eq!(g[0], "1.18.2");
        assert_eq!(g[27], "1.7.10");
        assert!(g.contains(&"1.12.2".to_string()));
    }

    /// Downloads the source and builds the client with the private toolchain (takes minutes and
    /// needs the network), so it only runs when asked: `cargo test -- --ignored builds_for_real`.
    #[test]
    #[ignore]
    fn builds_for_real() {
        std::env::set_var("BLITZ_PRIVATE_BUILD_TOOLS", "1");
        // the client must build into its own folder, wherever this test is run from
        std::env::remove_var("CARGO_TARGET_DIR");
        let dir = std::env::temp_dir().join("blitz-real-build");
        let app = App::new(dir);
        let run = Run::new();
        let r = app.prepare_rust(&run);
        let (logs, _) = run.logs_from(0);
        let n = logs.len();
        println!("{}", logs[n.saturating_sub(40)..].join("\n"));
        let bin = r.unwrap();
        assert!(bin.is_file());
        println!("BUILT {}", bin.display());
    }
}
