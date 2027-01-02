// no black console window behind the launcher on Windows (`--version` still prints when piped)
#![cfg_attr(windows, windows_subsystem = "windows")]

mod app;
mod appearance;
mod autostart;
mod windowicon;
mod connmon;
mod netlog;
mod share;
mod auth;
mod bedrock;
mod builddeps;
mod forge;
mod gui;
mod http;
mod java;
mod launch;
mod mods;
mod packs;
mod profile;
mod blitzclient;
mod devtools;
mod rustclient;
mod updater;
mod util;

use std::path::PathBuf;

fn main() -> eframe::Result<()> {
    netlog::init();
    if std::env::args().any(|a| a == "--version") {
        println!("Blitz Launcher {}", updater::VERSION);
        return Ok(());
    }
    let cfg = dirs::config_dir().unwrap_or_else(std::env::temp_dir);
    let root: PathBuf = cfg.join("BlitzLauncher");
    let old = cfg.join("CubbyLauncher");
    if old.exists() && !root.exists() {
        let _ = std::fs::rename(&old, &root); // this launcher used to be called Cubby: keep its data
    }
    // a newer version downloaded earlier takes over right here
    updater::maybe_jump(&root);
    let app = app::App::new(root);
    {
        // a stored sign-in only counts once Microsoft has accepted it this run
        let a = app.clone();
        std::thread::spawn(move || a.verify_loop());
    }

    let icon = gui::images::decode_image(include_bytes!("../assets/logo.png"), 256).map(|i| eframe::egui::IconData {
        rgba: i.pix,
        width: i.w as u32,
        height: i.h as u32,
    });
    let mut vp = eframe::egui::ViewportBuilder::default()
        .with_title("Blitz Launcher")
        .with_app_id("blitz-launcher")
        .with_inner_size([1180.0, 760.0])
        .with_min_inner_size([900.0, 600.0]);
    if let Some(i) = icon {
        vp = vp.with_icon(i);
    }
    let options = eframe::NativeOptions { viewport: vp, ..Default::default() };
    eframe::run_native(
        "Blitz Launcher",
        options,
        Box::new(move |cc| Ok(Box::new(gui::BlitzApp::new(cc, app)))),
    )
}
