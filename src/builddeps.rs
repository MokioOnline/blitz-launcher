//! The system tools the Stevenarella build needs, installed for the person instead of asking
//! them to open a terminal.
//!
//! The tools the Stevenarella build needs (a C compiler and linker, and on Linux pkg-config plus
//! the OpenSSL and XCB development files), set up without the person doing anything.
//!
//! * Linux: if the system already has them they are used. Otherwise the launcher downloads its
//!   own private copy into its data folder (micromamba plus conda-forge's compiler, pkg-config,
//!   OpenSSL and XCB) and builds with that. It needs no administrator rights, shows no password
//!   window, changes nothing outside the launcher's folder and works on any distro.
//! * macOS: Apple's command line tools, installed in the background behind the standard
//!   administrator password window; the system's install window is the fallback.
//! * Windows: the Visual Studio C++ build tools, downloaded and run through the UAC window
//!   ("Do you want to allow this app to make changes to your device?").
//!
//! When none of that works, the error says exactly what to run.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use crate::app::Run;
use crate::util::{Error, Result};

/// Runs a program quietly; true when it exits with success.
fn quiet(prog: &str, args: &[&str]) -> bool {
    Command::new(prog)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

/// Runs `cmd` (feeding it `input` on stdin if given), copying everything it prints into the
/// console. Returns its exit code.
fn run_logged(mut cmd: Command, run: &Run, input: Option<String>) -> Result<Option<i32>> {
    cmd.stdin(if input.is_some() { Stdio::piped() } else { Stdio::null() }).stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = cmd.spawn().map_err(|e| Error::new(format!("could not start the installer: {}", e)))?;
    if let (Some(text), Some(mut si)) = (input, child.stdin.take()) {
        use std::io::Write;
        let _ = si.write_all(text.as_bytes());
    }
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
    Ok(status.code())
}

/// What to tell the person to run themselves when the automatic install is not possible.
pub fn manual_hint() -> String {
    #[cfg(target_os = "linux")]
    {
        match installer_for(&|f| Path::new(f).exists()) {
            Some(i) => format!("sudo {}", i),
            None => "a C compiler, make, pkg-config, OpenSSL dev files and the XCB dev files".to_string(),
        }
    }
    #[cfg(target_os = "macos")]
    {
        "xcode-select --install".to_string()
    }
    #[cfg(windows)]
    {
        "install the Visual Studio Build Tools with the \"Desktop development with C++\" workload (https://visualstudio.microsoft.com/visual-cpp-build-tools/)".to_string()
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
    {
        "a C compiler and linker".to_string()
    }
}

/// Extra settings the build runs with when it uses the launcher's own private tools.
#[derive(Default, Debug)]
pub struct BuildEnv {
    /// Folders to add to the end of PATH.
    pub path: Vec<PathBuf>,
    /// Environment variables for cargo.
    pub vars: Vec<(String, String)>,
}

impl BuildEnv {
    pub fn apply(&self, cmd: &mut Command) {
        for (k, v) in &self.vars {
            cmd.env(k, v);
        }
    }
}

/// Makes sure the build tools are there, installing them when they are not. `shared` is the
/// launcher's data folder, where a private copy goes. Returns what the build must be run with.
pub fn ensure(run: &Run, shared: &Path) -> Result<BuildEnv> {
    #[cfg(target_os = "linux")]
    {
        linux::ensure(run, shared)
    }
    #[cfg(target_os = "macos")]
    {
        let _ = shared;
        macos::ensure(run)?;
        Ok(BuildEnv::default())
    }
    #[cfg(windows)]
    {
        let _ = shared;
        windows::ensure(run)?;
        Ok(BuildEnv::default())
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
    {
        let _ = (run, shared);
        Ok(BuildEnv::default())
    }
}

/* ------------------------------------------------------------------ */
/* Linux                                                                */
/* ------------------------------------------------------------------ */

/// The command that installs the tools system-wide, judged by which package manager exists
/// (`has` tests a path). Only used to tell the person what to run if the private copy fails.
fn installer_for(has: &dyn Fn(&str) -> bool) -> Option<&'static str> {
    if has("/usr/bin/apt-get") {
        Some("apt-get install -y build-essential cmake pkg-config libssl-dev libfontconfig1-dev libxcb1-dev libxcb-render0-dev libxcb-shape0-dev libxcb-xfixes0-dev")
    } else if has("/usr/bin/dnf") {
        Some("dnf install -y gcc gcc-c++ make cmake pkgconf-pkg-config openssl-devel fontconfig-devel libxcb-devel")
    } else if has("/usr/bin/pacman") {
        Some("pacman -S --needed --noconfirm base-devel cmake pkgconf openssl fontconfig libxcb")
    } else if has("/usr/bin/zypper") {
        Some("zypper --non-interactive install gcc gcc-c++ make cmake pkg-config libopenssl-devel fontconfig-devel libxcb-devel")
    } else {
        None
    }
}

#[cfg(target_os = "linux")]
mod linux {
    use super::*;
    use std::fs;

    /// Bumped when the list of packages changes, so an older private copy is replaced.
    const TOOLSET: &str = "3";

    /// Besides the compiler: pkg-config and the libraries the client links against (OpenSSL,
    /// XCB, fontconfig with FreeType and Expat), and make and cmake because building FreeType
    /// (a dependency) runs cmake.
    const PACKAGES: [&str; 9] = ["pkg-config", "make", "cmake", "ninja", "openssl", "libxcb", "fontconfig", "freetype", "expat"];

    /// Where micromamba is downloaded from (one static program).
    fn micromamba_url(platform: &str) -> String {
        format!("https://github.com/mamba-org/micromamba-releases/releases/latest/download/micromamba-{}", platform)
    }

    /// (conda platform, conda compiler prefix, cargo's name for the Rust target in variables).
    fn target() -> Option<(&'static str, &'static str, &'static str)> {
        if cfg!(target_arch = "x86_64") {
            Some(("linux-64", "x86_64-conda-linux-gnu", "X86_64_UNKNOWN_LINUX_GNU"))
        } else if cfg!(target_arch = "aarch64") {
            Some(("linux-aarch64", "aarch64-conda-linux-gnu", "AARCH64_UNKNOWN_LINUX_GNU"))
        } else {
            None
        }
    }

    /// Does the system already have a compiler, pkg-config and the libraries the build links
    /// against? (Setting BLITZ_PRIVATE_BUILD_TOOLS=1 pretends it does not, to test the private copy.)
    pub fn tools_present() -> bool {
        if std::env::var_os("BLITZ_PRIVATE_BUILD_TOOLS").is_some() {
            return false;
        }
        let have_cc = quiet("cc", &["--version"]) || quiet("gcc", &["--version"]) || quiet("clang", &["--version"]);
        have_cc
            && quiet("cmake", &["--version"])
            && quiet("pkg-config", &["--version"])
            && quiet("pkg-config", &["--exists", "openssl", "xcb", "fontconfig"])
    }

    pub fn ensure(run: &Run, shared: &Path) -> Result<BuildEnv> {
        if tools_present() {
            return Ok(BuildEnv::default());
        }
        private(run, shared)
    }

    fn fail(why: &str) -> Error {
        Error::new(format!(
            "Stevenarella needs build tools and the launcher could not set up its own copy ({}). \
             Check your connection and press Play again, or install them yourself with: {}",
            why,
            manual_hint()
        ))
    }

    /// Downloads (once) and uses the launcher's own compiler, pkg-config, OpenSSL and XCB.
    fn private(run: &Run, shared: &Path) -> Result<BuildEnv> {
        let (platform, ctriple, tup) = target().ok_or_else(|| fail("this processor type is not supported"))?;
        let root = shared.join("build-tools");
        let env = root.join("env");
        let ready = root.join("ready");
        let bin = env.join("bin");
        let lib = env.join("lib");
        let gcc = bin.join(format!("{}-gcc", ctriple));

        let up_to_date = fs::read_to_string(&ready).map_or(false, |t| t.trim() == TOOLSET) && gcc.is_file();
        if !up_to_date {
            fs::create_dir_all(&root)?;
            let mm = root.join("micromamba");
            if !mm.is_file() {
                run.set_phase("Downloading the build tools installer (first time only)", 0);
                run.log_line("[launcher] The build tools for Stevenarella are missing; setting up a private copy (no admin rights needed)");
                crate::http::fetch(&micromamba_url(platform), &mm, 0, "").map_err(|e| fail(&format!("the download failed: {}", e)))?;
                {
                    use std::os::unix::fs::PermissionsExt;
                    fs::set_permissions(&mm, fs::Permissions::from_mode(0o755))?;
                }
            }
            let _ = fs::remove_file(&ready);
            let _ = fs::remove_dir_all(&env);
            run.set_phase("Installing the build tools (first time only, a few minutes)", 0);
            let mut cmd = Command::new(&mm);
            cmd.args(["create", "-y", "-p"])
                .arg(&env)
                .args(["-c", "conda-forge", "--override-channels"])
                .arg(format!("gcc_{}", platform))
                .arg(format!("gxx_{}", platform))
                .args(PACKAGES)
                .env("MAMBA_ROOT_PREFIX", root.join("mamba"))
                .env("MAMBA_NO_BANNER", "1");
            let code = run_logged(cmd, run, None)?;
            if code != Some(0) || !gcc.is_file() || !bin.join("pkg-config").is_file() {
                return Err(fail("the install did not finish, see the console"));
            }
            // the download cache is not needed once everything is unpacked
            let _ = fs::remove_dir_all(root.join("mamba"));
            fs::write(&ready, TOOLSET)?;
            run.log_line("[launcher] Build tools ready");
        }

        let s = |p: &Path| p.to_string_lossy().to_string();
        let pc = format!("{}:{}", s(&lib.join("pkgconfig")), s(&env.join("share").join("pkgconfig")));
        let mut rustflags = std::env::var("RUSTFLAGS").unwrap_or_default();
        if !rustflags.is_empty() {
            rustflags.push(' ');
        }
        // the program finds the libraries it was linked against here when it starts
        rustflags.push_str(&format!("-C link-arg=-Wl,-rpath,{}", s(&lib)));
        let vars = vec![
            ("CC".to_string(), s(&gcc)),
            ("CXX".to_string(), s(&bin.join(format!("{}-g++", ctriple)))),
            ("AR".to_string(), s(&bin.join(format!("{}-ar", ctriple)))),
            (format!("CARGO_TARGET_{}_LINKER", tup), s(&gcc)),
            ("PKG_CONFIG".to_string(), s(&bin.join("pkg-config"))),
            // LIBDIR replaces the system search path, so only the private libraries are seen
            ("PKG_CONFIG_LIBDIR".to_string(), pc),
            ("PKG_CONFIG_PATH".to_string(), String::new()),
            ("OPENSSL_DIR".to_string(), s(&env)),
            ("RUSTFLAGS".to_string(), rustflags),
        ];
        Ok(BuildEnv { path: vec![bin], vars })
    }
}

/* ------------------------------------------------------------------ */
/* macOS                                                                */
/* ------------------------------------------------------------------ */

#[cfg(target_os = "macos")]
mod macos {
    use super::*;

    /// Run as administrator: asks Software Update for the command line tools and installs them.
    const SCRIPT: &str = r#"#!/bin/sh
marker=/tmp/.com.apple.dt.CommandLineTools.installondemand.in-progress
touch "$marker"
label=$(softwareupdate -l 2>&1 | grep -E 'Label: Command Line Tools|^[[:space:]]*\* Command Line Tools' | sed -E 's/^[[:space:]]*\* (Label: )?//' | sort -V | tail -n 1)
if [ -n "$label" ]; then
  softwareupdate -i "$label" --verbose
fi
rm -f "$marker"
"#;

    pub fn ensure(run: &Run) -> Result<()> {
        if quiet("xcode-select", &["-p"]) {
            return Ok(());
        }
        run.set_phase("Waiting for your permission to install Apple's developer tools", 0);
        run.log_line("[launcher] Apple's command line tools are missing; installing them");
        // 1. in the background, behind the normal administrator password window
        let path = format!("/tmp/blitz-install-clt-{}.sh", std::process::id());
        if std::fs::write(&path, SCRIPT).is_ok() {
            let mut cmd = Command::new("osascript");
            cmd.arg("-e").arg(format!("do shell script \"/bin/sh {}\" with administrator privileges", path));
            run.set_phase("Installing Apple's developer tools (first time only, a few minutes)", 0);
            let _ = run_logged(cmd, run, None);
            let _ = std::fs::remove_file(&path);
            if quiet("xcode-select", &["-p"]) {
                run.log_line("[launcher] Developer tools installed");
                return Ok(());
            }
        }
        // 2. the system's own install window; wait for it (up to 40 minutes)
        run.set_phase("Installing Apple's developer tools: click Install in the window that appeared", 0);
        let _ = Command::new("xcode-select").arg("--install").stdin(Stdio::null()).status();
        for _ in 0..480 {
            std::thread::sleep(std::time::Duration::from_secs(5));
            if quiet("xcode-select", &["-p"]) {
                run.log_line("[launcher] Developer tools installed");
                return Ok(());
            }
        }
        Err(Error::new("Apple's developer tools were not installed. Run `xcode-select --install` in Terminal, then press Play again."))
    }
}

/* ------------------------------------------------------------------ */
/* Windows                                                              */
/* ------------------------------------------------------------------ */

/// Quotes text for a PowerShell single-quoted string.
#[cfg_attr(not(windows), allow(dead_code))]
fn ps_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "''"))
}

#[cfg(windows)]
mod windows {
    use super::*;
    use std::os::windows::process::CommandExt;

    const BOOTSTRAPPER: &str = "https://aka.ms/vs/17/release/vs_BuildTools.exe";
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    /// Is the Visual Studio C++ toolchain installed? (`vswhere` ships with the installer.)
    fn has_msvc() -> bool {
        let Some(pf) = std::env::var_os("ProgramFiles(x86)") else { return false };
        let vswhere = Path::new(&pf).join("Microsoft Visual Studio").join("Installer").join("vswhere.exe");
        if !vswhere.is_file() {
            return false;
        }
        Command::new(vswhere)
            .args(["-products", "*", "-requires", "Microsoft.VisualStudio.Component.VC.Tools.x86.x64", "-property", "installationPath"])
            .stdin(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .map(|o| !String::from_utf8_lossy(&o.stdout).trim().is_empty())
            .unwrap_or(false)
    }

    pub fn ensure(run: &Run) -> Result<()> {
        if has_msvc() {
            return Ok(());
        }
        let manual = |why: &str| {
            Error::new(format!(
                "Stevenarella needs the Visual Studio C++ build tools, which could not be installed automatically ({}). Please {}, then press Play again.",
                why,
                manual_hint()
            ))
        };
        run.set_phase("Downloading the C++ build tools installer", 0);
        run.log_line("[launcher] The Visual Studio C++ build tools are missing; downloading Microsoft's installer");
        let exe = std::env::temp_dir().join("blitz-vs_BuildTools.exe");
        let _ = std::fs::remove_file(&exe);
        crate::http::fetch(BOOTSTRAPPER, &exe, 0, "").map_err(|e| manual(&format!("the download failed: {}", e)))?;

        run.set_phase("Waiting for your permission to install the C++ build tools", 0);
        // Start-Process -Verb RunAs is what makes Windows show its "allow this app to make
        // changes to your device?" window; -Wait keeps us here until the install is done.
        let args = "--quiet --wait --norestart --nocache --add Microsoft.VisualStudio.Workload.VCTools --includeRecommended";
        let script = format!(
            "$ErrorActionPreference = 'Stop'; $p = Start-Process -FilePath {} -ArgumentList {} -Verb RunAs -Wait -PassThru; exit $p.ExitCode",
            ps_quote(&exe.to_string_lossy()),
            ps_quote(args)
        );
        let mut cmd = Command::new("powershell");
        cmd.args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-Command", &script]).creation_flags(CREATE_NO_WINDOW);
        run.set_phase("Installing the C++ build tools (first time only, this takes a while)", 0);
        let code = run_logged(cmd, run, None)?;
        let _ = std::fs::remove_file(&exe);
        // 3010 means "done, restart when convenient"
        if !matches!(code, Some(0) | Some(3010)) {
            return Err(manual("permission was not given or the install did not finish"));
        }
        if !has_msvc() {
            return Err(manual("they are still missing after the install"));
        }
        run.log_line("[launcher] C++ build tools installed");
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picks_the_installer_of_the_distro() {
        let only = |p: &'static str| move |f: &str| f == p;
        assert!(installer_for(&only("/usr/bin/apt-get")).unwrap().starts_with("apt-get install -y build-essential"));
        assert!(installer_for(&only("/usr/bin/dnf")).unwrap().contains("openssl-devel"));
        assert!(installer_for(&only("/usr/bin/pacman")).unwrap().contains("--noconfirm"));
        assert!(installer_for(&only("/usr/bin/zypper")).unwrap().contains("--non-interactive"));
        assert!(installer_for(&|_| false).is_none());
    }

    #[test]
    fn quotes_for_powershell() {
        assert_eq!(ps_quote("C:\\Users\\O'Neil\\x.exe"), "'C:\\Users\\O''Neil\\x.exe'");
    }

    /// Downloads and unpacks the private toolchain, so it only runs when asked:
    /// `cargo test -- --ignored private_toolchain`.
    #[test]
    #[ignore]
    #[cfg(target_os = "linux")]
    fn private_toolchain() {
        std::env::set_var("BLITZ_PRIVATE_BUILD_TOOLS", "1");
        let dir = std::env::temp_dir().join("blitz-private-toolchain-test");
        let run = Run::new();
        let r = ensure(&run, &dir);
        let (logs, _) = run.logs_from(0);
        println!("{}", logs.join("\n"));
        let env = r.unwrap();
        assert!(env.vars.iter().any(|(k, v)| k == "CC" && Path::new(v).is_file()));
    }
}
