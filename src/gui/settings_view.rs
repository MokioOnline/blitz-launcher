//! Settings screen.

use eframe::egui::{self, Ui};

use super::dialogs::{ConfirmAction, ConfirmDlg};
use super::theme::*;
use super::widgets::*;
use super::Cx;
use crate::app::Settings;

pub struct SetState {
    java: String,
    jvm: String,
    w: String,
    h: String,
    confirm: String,
    mem: i64,
    full: bool,
    console: bool,
    auto_update: bool,
    developer: bool,
}

impl SetState {
    pub fn new() -> SetState {
        SetState {
            java: String::new(),
            jvm: String::new(),
            w: String::new(),
            h: String::new(),
            confirm: String::new(),
            mem: 2048,
            full: false,
            console: false,
            auto_update: true,
            developer: false,
        }
    }

    pub fn fill(&mut self, st: &Settings) {
        self.java = st.java_path.clone();
        self.jvm = st.jvm_args.clone();
        self.w = if st.width > 0 { st.width.to_string() } else { String::new() };
        self.h = if st.height > 0 { st.height.to_string() } else { String::new() };
        self.mem = if st.default_memory_mb == 0 { 2048 } else { st.default_memory_mb };
        self.full = st.fullscreen;
        self.console = st.console_on_launch;
        self.auto_update = st.auto_update;
        self.developer = st.developer;
    }
}

pub fn draw_settings(ui: &mut Ui, cx: &mut Cx) {
    let h = cx.h;
    let pw = ui.available_width();
    page_header(ui, "Settings", "Tune Java, memory and the game window.");
    let mut wipe: Option<&'static str> = None;
    let save;
    {
        let s = &mut cx.st.set;
        panel(ui, pw, false, |ui| {
            panel_title(ui, "Java", false);
            hint(ui, "Leave empty and Blitz downloads the right Java for each Minecraft version automatically.");
            label(ui, "Custom Java path (optional)");
            field(ui, &mut s.java, "automatic", pw - 42.0);
            ui.horizontal(|ui| {
                ui.label(med("Default memory for new instances: ", 14.0));
                ui.label(bold(mb_text(s.mem), 14.0));
            });
            ui.spacing_mut().slider_width = pw - 52.0;
            ui.add(egui::Slider::new(&mut s.mem, 1024..=16384).step_by(512.0).show_value(false));
            label(ui, "Extra Java options for every instance (optional)");
            field(ui, &mut s.jvm, "-XX:+UseG1GC", pw - 42.0);
        });
        ui.add_space(8.0);
        panel(ui, pw, false, |ui| {
            panel_title(ui, "Game window", false);
            hint(ui, "Default size for every instance. An instance's own Options can override it.");
            ui.horizontal(|ui| {
                let fw = (pw - 42.0 - 14.0) / 2.0;
                ui.vertical(|ui| {
                    label(ui, "Width");
                    num_field(ui, &mut s.w, "auto", fw);
                });
                ui.vertical(|ui| {
                    label(ui, "Height");
                    num_field(ui, &mut s.h, "auto", fw);
                });
            });
            ui.checkbox(&mut s.full, reg("Start the game in fullscreen", 14.0));
        });
        ui.add_space(8.0);
        panel(ui, pw, false, |ui| {
            panel_title(ui, "Launcher", false);
            ui.checkbox(&mut s.console, reg("Open the game log when I press Play", 14.0));
            ui.checkbox(&mut s.auto_update, reg("Update Blitz automatically when a new version is released", 14.0));
            ui.horizontal(|ui| {
                if btn_small(ui, "Check for updates now", Kind::Ghost, true, egui::vec2(190.0, 30.0)).clicked() {
                    crate::updater::request_check();
                }
                hint(ui, &crate::updater::status_line());
            });
            hint(ui, &format!("This is Blitz {}.", crate::updater::VERSION));
        });
        ui.add_space(8.0);
        panel(ui, pw, false, |ui| {
            panel_title(ui, "Developer", false);
            ui.checkbox(&mut s.developer, reg("Turn on the Developer menu", 14.0));
            hint(
                ui,
                "Adds a Developer button to the sidebar: run Minecraft in any version with Fabric, Quilt, Forge or NeoForge from your own mod and pack projects. Saved code changes are built and applied to the running game, and one button restarts it and drops you back in your world.",
            );
        });
        ui.add_space(8.0);
        panel(ui, pw, true, |ui| {
            panel_title(ui, "Remove Blitz from this computer", true);
            hint(
                ui,
                "Permanently deletes everything Blitz stored here: all instances, worlds, mods, settings, downloaded Java and game files. This cannot be undone. Back up any worlds you want to keep first (open an instance's Folder).",
            );
            ui.label(reg("Type DELETE to unlock", 14.0));
            field(ui, &mut s.confirm, "", pw - 42.0);
            let ok = s.confirm == "DELETE";
            ui.horizontal(|ui| {
                let bw = (pw - 42.0 - 10.0) / 2.0;
                if btn(ui, "Erase all data", Kind::Danger, ok, egui::vec2(bw, 42.0)).clicked() {
                    wipe = Some("data");
                }
                if btn(ui, "Uninstall Blitz completely", Kind::Danger, ok, egui::vec2(bw, 42.0)).clicked() {
                    wipe = Some("uninstall");
                }
            });
            hint(ui, "\"Erase all data\" keeps the program. \"Uninstall\" also deletes the Blitz program file itself.");
        });
        ui.add_space(8.0);
        save = button_row(ui, 44.0, &[("Save settings", Kind::Primary, true, 190.0)]).is_some();
    }
    if !cx.snap.data_dir.is_empty() {
        ui.vertical_centered(|ui| hint(ui, &format!("Game data is stored in {}", cx.snap.data_dir)));
    }
    if save {
        let s = &cx.st.set;
        let mut req = cx.snap.settings.clone();
        req.java_path = s.java.clone();
        req.default_memory_mb = s.mem;
        req.jvm_args = s.jvm.clone();
        req.width = s.w.parse().unwrap_or(0);
        req.height = s.h.parse().unwrap_or(0);
        req.fullscreen = s.full;
        req.console_on_launch = s.console;
        req.auto_update = s.auto_update;
        req.developer = s.developer;
        h.spawn(move |h| {
            h.report(h.app.update_settings(req), "Settings saved");
            h.refresh();
        });
    }
    if let Some(mode) = wipe {
        let (msg, ok) = if mode == "uninstall" {
            ("Uninstall Blitz and delete ALL its data, including every world? This cannot be undone.", "Uninstall")
        } else {
            ("Erase ALL Blitz data, including every world? This cannot be undone.", "Erase all data")
        };
        cx.st.confirm = Some(ConfirmDlg {
            title: "Are you sure?".into(),
            msg: msg.into(),
            ok: ok.into(),
            danger: true,
            action: ConfirmAction::Wipe(mode.to_string()),
        });
    }
}
