//! Each instance's own logo as the game window's icon in the taskbar (the dock on macOS).
//!
//! Minecraft sets one icon for every game, so after the window appears the launcher replaces it:
//!  - Linux: the window's `_NET_WM_ICON` property (works on X11 and, through XWayland, on Wayland desktops),
//!  - Windows: `WM_SETICON`, sent by a small PowerShell script that waits for the window,
//!  - macOS: the JVM's own `-Xdock:icon` and `-Xdock:name` options (see `launch.rs`).

use std::path::PathBuf;
use std::sync::Arc;

use crate::app::{App, Instance, Run};

const BLOCK: &[u8] = include_bytes!("../assets/block.png");
const BLITZ: &[u8] = include_bytes!("../assets/logo.png");

/// The PNG of this instance's logo (the chosen one: block, Blitz logo or its own picture).
pub fn png_for(app: &App, inst: &Instance) -> Vec<u8> {
    match inst.icon.as_str() {
        "blitz" => BLITZ.to_vec(),
        "custom" => std::fs::read(app.inst_dir(&inst.id).join("icon.png")).unwrap_or_else(|_| BLOCK.to_vec()),
        _ => BLOCK.to_vec(),
    }
}

/// The logo saved as a file next to the instance (for the dock on macOS and the script on Windows).
pub fn icon_file(app: &App, inst: &Instance) -> Option<PathBuf> {
    let p = app.inst_dir(&inst.id).join("window-icon.png");
    std::fs::write(&p, png_for(app, inst)).ok()?;
    Some(p)
}

/// The logo at several sizes as `(width, height, straight RGBA)`.
pub fn sizes(png: &[u8]) -> Vec<(u32, u32, Vec<u8>)> {
    let Ok(img) = image::load_from_memory(png) else { return Vec::new() };
    [16u32, 32, 48, 64, 128]
        .iter()
        .map(|&n| {
            let r = img.resize_exact(n, n, image::imageops::FilterType::Lanczos3).to_rgba8();
            (n, n, r.into_raw())
        })
        .collect()
}

/// Start looking for the game's window (it takes the game a while to open it) and give it the logo.
pub fn apply_later(app: &App, inst: &Instance, pid: u32, run: Arc<Run>) {
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let icons = sizes(&png_for(app, inst));
        std::thread::spawn(move || x11::apply(pid, &icons, &run));
    }
    #[cfg(windows)]
    {
        if let Some(png) = icon_file(app, inst) {
            std::thread::spawn(move || windows::apply(pid, &png, &run));
        }
    }
    #[cfg(not(any(all(unix, not(target_os = "macos")), windows)))]
    {
        let _ = (app, inst, pid, run);
    }
}

#[cfg(all(unix, not(target_os = "macos")))]
pub mod x11 {
    use super::*;
    use std::time::Duration;
    use x11rb::connection::Connection;
    use x11rb::protocol::xproto::{AtomEnum, ConnectionExt, PropMode, Window};
    use x11rb::wrapper::ConnectionExt as _;

    fn atom(c: &impl Connection, name: &str) -> Result<u32, String> {
        c.intern_atom(false, name.as_bytes()).map_err(|e| e.to_string())?.reply().map(|r| r.atom).map_err(|e| e.to_string())
    }

    /// `_NET_WM_ICON`: for each size, width, height and then one ARGB number per pixel.
    pub fn icon_data(icons: &[(u32, u32, Vec<u8>)]) -> Vec<u32> {
        let mut data = Vec::new();
        for (w, h, rgba) in icons {
            data.push(*w);
            data.push(*h);
            for px in rgba.chunks_exact(4) {
                data.push(((px[3] as u32) << 24) | ((px[0] as u32) << 16) | ((px[1] as u32) << 8) | px[2] as u32);
            }
        }
        data
    }

    fn windows_of(c: &impl Connection, root: Window) -> Result<Vec<Window>, String> {
        // the window manager's list of application windows, when there is one
        let list = atom(c, "_NET_CLIENT_LIST")?;
        let r = c.get_property(false, root, list, AtomEnum::WINDOW, 0, 4096).map_err(|e| e.to_string())?.reply().map_err(|e| e.to_string())?;
        if let Some(v) = r.value32() {
            let v: Vec<Window> = v.collect();
            if !v.is_empty() {
                return Ok(v);
            }
        }
        // no window manager list: look through the window tree
        let mut out = Vec::new();
        let mut todo = vec![(root, 0)];
        while let Some((w, depth)) = todo.pop() {
            out.push(w);
            if depth < 3 {
                if let Ok(t) = c.query_tree(w).map_err(|e| e.to_string())?.reply() {
                    todo.extend(t.children.into_iter().map(|k| (k, depth + 1)));
                }
            }
        }
        Ok(out)
    }

    /// Give every window of this process the icons. Returns how many windows were changed.
    pub fn set_icon(pid: u32, icons: &[(u32, u32, Vec<u8>)]) -> Result<usize, String> {
        let (c, screen) = x11rb::connect(None).map_err(|e| e.to_string())?;
        let root = c.setup().roots[screen].root;
        let (pid_atom, icon_atom) = (atom(&c, "_NET_WM_PID")?, atom(&c, "_NET_WM_ICON")?);
        let data = icon_data(icons);
        let mut n = 0;
        for w in windows_of(&c, root)? {
            let Ok(cookie) = c.get_property(false, w, pid_atom, AtomEnum::CARDINAL, 0, 1) else { continue };
            let Ok(r) = cookie.reply() else { continue };
            if r.value32().and_then(|mut v| v.next()) == Some(pid) {
                c.change_property32(PropMode::REPLACE, w, icon_atom, AtomEnum::CARDINAL, &data).map_err(|e| e.to_string())?;
                n += 1;
            }
        }
        // a round trip to the server: when it answers, every change above has been applied
        c.get_input_focus().map_err(|e| e.to_string())?.reply().map_err(|e| e.to_string())?;
        Ok(n)
    }

    /// The window appears some time after the game starts, and the game sets its own icon right then,
    /// so keep trying for two minutes and set ours again a few times after it is found.
    pub fn apply(pid: u32, icons: &[(u32, u32, Vec<u8>)], run: &Run) {
        apply_with(pid, icons, run, 120, Duration::from_secs(1), Duration::from_secs(3));
    }

    /// `tries` looks, `wait` between looks while there is no window, `again` between the repeats once there is.
    pub fn apply_with(pid: u32, icons: &[(u32, u32, Vec<u8>)], run: &Run, tries: u32, wait: Duration, again: Duration) {
        if icons.is_empty() || std::env::var_os("DISPLAY").is_none() {
            return;
        }
        let mut found = 0;
        for _ in 0..tries {
            if run.inner.lock().unwrap().state != "running" {
                return;
            }
            match set_icon(pid, icons) {
                Ok(n) if n > 0 => {
                    found += 1;
                    if found == 1 {
                        run.log_line("[launcher] taskbar icon set to this instance's logo");
                    }
                    if found >= 6 {
                        return;
                    }
                    std::thread::sleep(again);
                }
                Ok(_) => std::thread::sleep(wait),
                Err(e) => {
                    run.log_line(&format!("[launcher] could not set the taskbar icon: {}", e));
                    return;
                }
            }
        }
    }
}

#[cfg(windows)]
pub mod windows {
    use super::*;
    use std::path::Path;

    /// Waits for the game's window and sends it the icon (a script, so nothing here depends on Windows-only code).
    pub const SCRIPT: &str = r#"param([uint32]$ProcId, [string]$Png)
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Drawing
Add-Type @"
using System; using System.Runtime.InteropServices; using System.Collections.Generic;
public class BlitzWin {
  public delegate bool EnumProc(IntPtr h, IntPtr l);
  [DllImport("user32.dll")] static extern bool EnumWindows(EnumProc p, IntPtr l);
  [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
  [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr h);
  [DllImport("user32.dll")] static extern IntPtr GetWindow(IntPtr h, uint cmd);
  [DllImport("user32.dll")] static extern IntPtr SendMessage(IntPtr h, int msg, IntPtr w, IntPtr l);
  public static List<IntPtr> Find(uint pid) {
    var r = new List<IntPtr>();
    EnumWindows((h, l) => { uint p; GetWindowThreadProcessId(h, out p); if (p == pid && IsWindowVisible(h) && GetWindow(h, 4) == IntPtr.Zero) r.Add(h); return true; }, IntPtr.Zero);
    return r;
  }
  public static void SetIcon(IntPtr h, IntPtr big, IntPtr small) { SendMessage(h, 0x80, (IntPtr)1, big); SendMessage(h, 0x80, (IntPtr)0, small); }
}
"@
$src = [System.Drawing.Bitmap]::FromFile($Png)
$big = (New-Object System.Drawing.Bitmap($src, 32, 32)).GetHicon()
$small = (New-Object System.Drawing.Bitmap($src, 16, 16)).GetHicon()
$done = 0
for ($i = 0; $i -lt 120; $i++) {
  if (-not (Get-Process -Id $ProcId -ErrorAction SilentlyContinue)) { break }
  $found = [BlitzWin]::Find($ProcId)
  if ($found.Count -gt 0) {
    foreach ($w in $found) { [BlitzWin]::SetIcon($w, $big, $small) }
    $done++
    if ($done -ge 6) { break }
    Start-Sleep -Seconds 3
  } else { Start-Sleep -Seconds 1 }
}
"#;

    pub fn apply(pid: u32, png: &Path, run: &Run) {
        let script = png.with_file_name("window-icon.ps1");
        if std::fs::write(&script, SCRIPT).is_err() {
            return;
        }
        let mut c = std::process::Command::new("powershell");
        c.args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-WindowStyle", "Hidden", "-File"]).arg(&script).arg("-ProcId").arg(pid.to_string()).arg("-Png").arg(png);
        crate::launch::hide_window(&mut c);
        match c.output() {
            Ok(o) if o.status.success() => run.log_line("[launcher] taskbar icon set to this instance's logo"),
            Ok(o) => run.log_line(&format!("[launcher] could not set the taskbar icon: {}", String::from_utf8_lossy(&o.stderr).lines().next().unwrap_or("script failed"))),
            Err(e) => run.log_line(&format!("[launcher] could not set the taskbar icon: {}", e)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_logo_is_a_png_that_can_be_cut_to_icon_sizes() {
        for png in [BLOCK, BLITZ] {
            let s = sizes(png);
            assert_eq!(s.iter().map(|x| x.0).collect::<Vec<_>>(), vec![16, 32, 48, 64, 128]);
            for (w, h, px) in &s {
                assert_eq!(px.len() as u32, w * h * 4);
                assert!(px.chunks_exact(4).any(|p| p[3] > 200), "the logo has visible pixels at {}x{}", w, h);
            }
        }
        assert!(sizes(b"not a picture").is_empty());
    }

    #[test]
    fn an_instance_uses_its_own_logo() {
        let root = std::env::temp_dir().join(format!("blitz-wicon-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let app = App::new(root.clone());
        let mut inst = Instance { id: "w1".into(), name: "x".into(), ..Default::default() };
        std::fs::create_dir_all(app.inst_dir("w1")).unwrap();
        assert_eq!(png_for(&app, &inst), BLOCK);
        inst.icon = "blitz".into();
        assert_eq!(png_for(&app, &inst), BLITZ);
        inst.icon = "custom".into();
        assert_eq!(png_for(&app, &inst), BLOCK, "a missing picture falls back to the block");
        std::fs::write(app.inst_dir("w1").join("icon.png"), b"mine").unwrap();
        assert_eq!(png_for(&app, &inst), b"mine".to_vec());
        let f = icon_file(&app, &inst).unwrap();
        assert_eq!(std::fs::read(f).unwrap(), b"mine".to_vec());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    #[test]
    fn the_icon_data_is_argb_with_each_size_after_its_dimensions() {
        let d = x11::icon_data(&[(2, 1, vec![255, 0, 0, 255, 0, 255, 0, 128])]);
        assert_eq!(d, vec![2, 1, 0xFFFF0000, 0x8000FF00]);
    }

    /// Needs an X server; skipped when there is none (run it with `xvfb-run` or under any desktop).
    #[cfg(all(unix, not(target_os = "macos")))]
    #[test]
    fn a_real_x11_window_of_this_process_gets_the_icon() {
        use x11rb::connection::Connection;
        use x11rb::protocol::xproto::*;
        use x11rb::wrapper::ConnectionExt as _;
        if std::env::var_os("DISPLAY").is_none() {
            eprintln!("no DISPLAY: skipping");
            return;
        }
        let Ok((c, screen)) = x11rb::connect(None) else { return };
        let root = c.setup().roots[screen].root;
        let win = c.generate_id().unwrap();
        c.create_window(0, win, root, 0, 0, 50, 50, 0, WindowClass::INPUT_OUTPUT, 0, &CreateWindowAux::new()).unwrap();
        let pid_atom = c.intern_atom(false, b"_NET_WM_PID").unwrap().reply().unwrap().atom;
        c.change_property32(PropMode::REPLACE, win, pid_atom, AtomEnum::CARDINAL, &[std::process::id()]).unwrap();
        c.flush().unwrap();
        // make sure the server has the window before another connection looks for it
        c.get_input_focus().unwrap().reply().unwrap();
        let icons = sizes(BLOCK);
        let n = x11::set_icon(std::process::id(), &icons).unwrap();
        assert!(n >= 1, "the window of this process was found");
        let icon_atom = c.intern_atom(false, b"_NET_WM_ICON").unwrap().reply().unwrap().atom;
        let r = c.get_property(false, win, icon_atom, AtomEnum::CARDINAL, 0, 100_000).unwrap().reply().unwrap();
        let got: Vec<u32> = r.value32().unwrap().collect();
        assert_eq!(got, x11::icon_data(&icons), "the property holds exactly the logo at every size");
        c.destroy_window(win).unwrap();
        c.flush().unwrap();
    }

    /// The game opens its window late and then sets its own icon; ours must still end up on it.
    #[cfg(all(unix, not(target_os = "macos")))]
    #[test]
    fn a_window_that_appears_late_and_resets_its_icon_still_ends_up_with_ours() {
        use std::time::Duration;
        use x11rb::connection::Connection;
        use x11rb::protocol::xproto::*;
        use x11rb::wrapper::ConnectionExt as _;
        if std::env::var_os("DISPLAY").is_none() {
            eprintln!("no DISPLAY: skipping");
            return;
        }
        let Ok((c, screen)) = x11rb::connect(None) else { return };
        let root = c.setup().roots[screen].root;
        let root_dir = std::env::temp_dir().join(format!("blitz-wicon2-{}", std::process::id()));
        let app = App::new(root_dir.clone());
        let run = app.run_for("late");
        run.inner.lock().unwrap().state = "running".into();
        let icons = sizes(BLITZ);
        let (icons2, run2) = (icons.clone(), run.clone());
        let looker = std::thread::spawn(move || x11::apply_with(std::process::id(), &icons2, &run2, 200, Duration::from_millis(30), Duration::from_millis(30)));
        std::thread::sleep(Duration::from_millis(400)); // the game is still loading: no window yet
        let win = c.generate_id().unwrap();
        c.create_window(0, win, root, 0, 0, 50, 50, 0, WindowClass::INPUT_OUTPUT, 0, &CreateWindowAux::new()).unwrap();
        let pid_atom = c.intern_atom(false, b"_NET_WM_PID").unwrap().reply().unwrap().atom;
        let icon_atom = c.intern_atom(false, b"_NET_WM_ICON").unwrap().reply().unwrap().atom;
        c.change_property32(PropMode::REPLACE, win, pid_atom, AtomEnum::CARDINAL, &[std::process::id()]).unwrap();
        // the game sets its own (all red) 16x16 icon right after opening
        let theirs: Vec<u32> = std::iter::once(16).chain(std::iter::once(16)).chain(std::iter::repeat(0xFFFF0000).take(256)).collect();
        c.change_property32(PropMode::REPLACE, win, icon_atom, AtomEnum::CARDINAL, &theirs).unwrap();
        c.get_input_focus().unwrap().reply().unwrap();
        looker.join().unwrap();
        let r = c.get_property(false, win, icon_atom, AtomEnum::CARDINAL, 0, 100_000).unwrap().reply().unwrap();
        let got: Vec<u32> = r.value32().unwrap().collect();
        assert_eq!(got, x11::icon_data(&icons), "ours replaced the game's own icon");
        assert!(run.logs_from(0).0.join("\n").contains("taskbar icon set"));
        c.destroy_window(win).unwrap();
        c.flush().unwrap();
        let _ = std::fs::remove_dir_all(&root_dir);
    }
}
