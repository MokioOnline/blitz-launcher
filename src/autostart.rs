//! Starting Blitz and the Blitz Client when the person logs in to the computer.
//!
//! A small file or registry entry is made that runs Blitz with `--play-client`:
//! Linux: ~/.config/autostart/blitz-launcher.desktop, macOS: a LaunchAgent, Windows: the Run key.

use std::fs;
use std::path::Path;

use crate::util::{Error, Result};

const ARG: &str = "--play-client";

/// Turn starting with the computer on or off.
pub fn set(enabled: bool) -> Result<()> {
    let exe = std::env::current_exe().map_err(|e| Error::new(format!("Cannot tell where Blitz is installed: {}", e)))?;
    platform(enabled, &exe)
}

/// At startup: make sure an existing entry points at the Blitz that is running now (it moves when Blitz updates).
pub fn sync(enabled: bool) {
    if enabled {
        let _ = set(true);
    }
}

/// The text of a Linux/freedesktop autostart entry.
pub fn desktop_entry(exe: &Path) -> Result<String> {
    let s = exe.to_string_lossy();
    if s.contains(['"', '`', '$', '\\', '\n', '%']) {
        return Err(Error::new("Blitz is in a folder whose name has characters that cannot be used for starting with the computer."));
    }
    Ok(format!(
        "[Desktop Entry]\nType=Application\nName=Blitz\nComment=Starts the Blitz Client when you log in\nExec=\"{}\" {}\nTerminal=false\nX-GNOME-Autostart-enabled=true\n",
        s, ARG
    ))
}

/// The text of a macOS LaunchAgent.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub fn mac_plist(exe: &Path) -> String {
    let esc = |s: &str| s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n<plist version=\"1.0\">\n<dict>\n  <key>Label</key><string>com.blitz.launcher</string>\n  <key>ProgramArguments</key>\n  <array><string>{}</string><string>{}</string></array>\n  <key>RunAtLoad</key><true/>\n</dict>\n</plist>\n",
        esc(&exe.to_string_lossy()),
        ARG
    )
}

/// Write or remove one entry file in `dir`.
pub fn apply_file(dir: &Path, name: &str, contents: Option<String>) -> Result<()> {
    let path = dir.join(name);
    match contents {
        Some(text) => {
            fs::create_dir_all(dir)?;
            fs::write(&path, text)?;
        }
        None => match fs::remove_file(&path) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e.into()),
        },
    }
    Ok(())
}

#[cfg(target_os = "linux")]
fn platform(on: bool, exe: &Path) -> Result<()> {
    let dir = dirs::config_dir().ok_or_else(|| Error::new("Cannot find your settings folder."))?.join("autostart");
    apply_file(&dir, "blitz-launcher.desktop", if on { Some(desktop_entry(exe)?) } else { None })
}

#[cfg(target_os = "macos")]
fn platform(on: bool, exe: &Path) -> Result<()> {
    let dir = dirs::home_dir().ok_or_else(|| Error::new("Cannot find your home folder."))?.join("Library/LaunchAgents");
    apply_file(&dir, "com.blitz.launcher.plist", if on { Some(mac_plist(exe)) } else { None })
}

#[cfg(windows)]
fn platform(on: bool, exe: &Path) -> Result<()> {
    const KEY: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";
    let mut c = std::process::Command::new("reg");
    if on {
        c.args(["add", KEY, "/v", "Blitz", "/t", "REG_SZ", "/d", &format!("\"{}\" {}", exe.display(), ARG), "/f"]);
    } else {
        c.args(["delete", KEY, "/v", "Blitz", "/f"]);
    }
    crate::launch::hide_window(&mut c);
    let out = c.output().map_err(|e| Error::new(format!("Cannot change the startup list: {}", e)))?;
    // deleting something that was never there is fine
    if on && !out.status.success() {
        return Err(Error::new("Windows did not accept the startup entry."));
    }
    Ok(())
}

#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
fn platform(_on: bool, _exe: &Path) -> Result<()> {
    Err(Error::new("Starting with the computer is not available on this system."))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn entries_start_blitz_with_the_play_client_flag() {
        let e = desktop_entry(Path::new("/opt/Blitz Launcher/blitz-launcher")).unwrap();
        assert!(e.contains("Exec=\"/opt/Blitz Launcher/blitz-launcher\" --play-client"));
        assert!(e.starts_with("[Desktop Entry]"));
        assert!(desktop_entry(Path::new("/tmp/we\"ird")).is_err());
        let p = mac_plist(Path::new("/Apps/A&B/blitz"));
        assert!(p.contains("/Apps/A&amp;B/blitz") && p.contains("--play-client") && p.contains("RunAtLoad"));
    }

    #[test]
    fn an_entry_can_be_made_and_removed_again() {
        let dir = std::env::temp_dir().join(format!("blitz-autostart-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        apply_file(&dir, "x.desktop", Some("hello".into())).unwrap();
        assert_eq!(fs::read_to_string(dir.join("x.desktop")).unwrap(), "hello");
        apply_file(&dir, "x.desktop", None).unwrap();
        assert!(!dir.join("x.desktop").exists());
        apply_file(&dir, "x.desktop", None).unwrap(); // removing nothing is not an error
        let _ = fs::remove_dir_all(&dir);
    }
}
