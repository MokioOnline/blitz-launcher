//! Launcher / Client mode: the brand header with its switch, and the one client page.
//!
//! Client mode is a bare launcher: a Play button for a plain Fabric game that has the mods from the
//! mods folder in it (see `blitzclient`), and a list of those mods. There are no settings.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use eframe::egui::{self, Id, Sense, Stroke, Ui};

use super::state::Handle;
use super::theme::*;
use super::widgets::*;
use super::{Cx, Mode, View};
use crate::blitzclient;

/// How often the mods folders are looked at while client mode is open (seconds). GitHub allows
/// 60 anonymous requests an hour, and each look costs one.
const CHECK_EVERY: f64 = 180.0;
/// How many mod names the page lists before saying "and N more".
const SHOW_MODS: usize = 14;

pub struct ClientState {
    checking: Arc<AtomicBool>,
    last_check: f64,
    check_now: bool,
}

impl ClientState {
    pub fn new() -> ClientState {
        ClientState { checking: Arc::new(AtomicBool::new(false)), last_check: f64::NEG_INFINITY, check_now: false }
    }

    fn start_check(&mut self, h: &Handle, now: f64) {
        self.last_check = now;
        if self.checking.swap(true, Ordering::SeqCst) {
            return;
        }
        let flag = self.checking.clone();
        h.spawn(move |h| {
            h.app.client_check();
            flag.store(false, Ordering::SeqCst);
            h.repaint();
        });
    }

    /// Once per frame: in client mode, look at the mods folders now and then, so a mod that was
    /// changed on GitHub (or dropped into the folder here) reaches the game by itself.
    fn tick(&mut self, ctx: &egui::Context, h: &Handle, client_mode: bool) {
        if !client_mode || !h.app.signed_in() {
            return;
        }
        let now = ctx.input(|i| i.time);
        if self.check_now || now - self.last_check > CHECK_EVERY {
            self.check_now = false;
            self.start_check(h, now);
        }
        ctx.request_repaint_after(Duration::from_secs(10));
    }
}

/// Switch mode, keeping the launcher page the person was on so coming back feels seamless.
pub fn set_mode(cx: &mut Cx, to: Mode) {
    if cx.st.mode == to {
        return;
    }
    cx.st.mode = to;
    match to {
        Mode::Client => {
            if !matches!(cx.st.view, View::Account | View::Settings) {
                cx.st.last_view = if cx.st.view == View::Console { View::Library } else { cx.st.view };
                cx.st.view = View::Client;
                cx.st.console_id.clear();
                cx.h.set_console("");
            }
            // look at the mods folders as soon as client mode opens
            cx.st.client.check_now = true;
        }
        Mode::Launcher => {
            if cx.st.view == View::Client {
                cx.st.view = cx.st.last_view;
            }
        }
    }
}

/* ------------------------------------------------------------------ */
/* Brand header + switch                                               */
/* ------------------------------------------------------------------ */

/// Logo, wordmark and the Launcher / Client switch at the top of the sidebar.
/// Plain on purpose: a flat two-button switch that changes instantly.
pub fn draw_brand(ui: &mut Ui, cx: &mut Cx) {
    let client = cx.st.mode == Mode::Client;

    ui.horizontal(|ui| {
        let size = egui::vec2(48.0, 48.0);
        ui.add(egui::Image::new((cx.st.logo.id(), size)).rounding(24.0));
        ui.add_space(2.0);
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            ui.add_space(3.0);
            ui.label(bold("Blitz", 25.0).color(ACCENT()));
            let cap = if client { "CLIENT MODE" } else { "LAUNCHER MODE" };
            ui.label(med(cap, 10.0).color(MUTED()));
        });
    });
    ui.add_space(12.0);

    let w = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(egui::vec2(w, 38.0), Sense::hover());
    let p = ui.painter().clone();
    p.rect_filled(rect, 10.0, FIELD_BG());
    p.rect_stroke(rect, 10.0, Stroke::new(1.0_f32, LINE()));

    let pad = 3.0;
    let half = (w - pad * 2.0) / 2.0;
    let items = [("Launcher", Mode::Launcher), ("Client", Mode::Client)];
    let mut clicked: Option<Mode> = None;
    for (i, (label, m)) in items.iter().enumerate() {
        let cell = egui::Rect::from_min_size(
            egui::pos2(rect.left() + pad + half * i as f32, rect.top() + pad),
            egui::vec2(half, rect.height() - pad * 2.0),
        );
        let resp = ui.interact(cell, Id::new(("mode-half", i)), Sense::click());
        let sel = cx.st.mode == *m;
        if sel {
            p.rect_filled(cell, 8.0, VIOLET());
        } else if resp.hovered() {
            p.rect_filled(cell, 8.0, overlay(0.06));
        }
        let col = if sel { ON_PRIMARY() } else { MUTED() };
        p.text(cell.center(), egui::Align2::CENTER_CENTER, label, font_bold(13.5), col);
        let tip = if *m == Mode::Client { "Switch to Client mode  (Ctrl+M)" } else { "Switch to Launcher mode  (Ctrl+M)" };
        if resp.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(tip).clicked() {
            clicked = Some(*m);
        }
    }
    if let Some(m) = clicked {
        set_mode(cx, m);
    }
}

/// Ctrl+M flips between the two modes from anywhere. Also runs the per-frame client upkeep.
pub fn handle_shortcut(cx: &mut Cx) {
    let client_mode = cx.st.mode == Mode::Client;
    cx.st.client.tick(cx.ctx, cx.h, client_mode);
    if cx.ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::M)) {
        let to = if cx.st.mode == Mode::Client { Mode::Launcher } else { Mode::Client };
        set_mode(cx, to);
    }
}

/* ------------------------------------------------------------------ */
/* The page                                                            */
/* ------------------------------------------------------------------ */

fn ago(secs: u64) -> String {
    match secs {
        0..=4 => "just now".to_string(),
        5..=59 => format!("{} seconds ago", secs),
        60..=119 => "a minute ago".to_string(),
        _ => format!("{} minutes ago", secs / 60),
    }
}

pub fn draw_client(ui: &mut Ui, cx: &mut Cx) {
    let ci = cx.snap.client.clone();
    let state = ci.as_ref().map(|v| v.status.state.clone()).unwrap_or_else(|| "idle".into());
    let phase = ci.as_ref().map(|v| v.status.phase.clone()).unwrap_or_default();
    let (done, total) = ci.as_ref().map(|v| (v.status.done, v.status.total)).unwrap_or((0, 0));
    let err = ci.as_ref().map(|v| v.status.err.clone()).unwrap_or_default();
    let id = ci.as_ref().map(|v| v.inst.id.clone());
    let mc = ci.as_ref().map(|v| v.inst.mc.clone()).unwrap_or_else(|| blitzclient::MC.to_string());
    let running = state == "running";
    let busy = blitzclient::launching() || state == "installing";
    let signed_in = cx.h.app.signed_in();
    let sync = blitzclient::last_sync();

    let (mut play, mut check, mut open_local, mut open_github, mut go_launcher) = (false, false, false, false, false);
    let mut stop: Option<String> = None;
    let mut log: Option<String> = None;

    ui.add_space(12.0);
    centered(ui, 680.0, |ui, w| {
        // --- Play ---
        panel(ui, w, false, |ui| {
            ui.horizontal(|ui| {
                tag(ui, &format!("Minecraft {}", mc), alpha(VIOLET(), 0.18), ACCENT());
                tag(ui, "Fabric", overlay(0.07), ACCENT());
                if running {
                    tag(ui, "RUNNING", rgba(0x59e0a0, 0.18), GREEN());
                }
            });
            ui.add_space(8.0);
            ui.label(bold("Blitz Client", 28.0));
            ui.add_space(2.0);
            ui.label(reg("Plays Minecraft with the mods from your mods folder, and nothing else.", 14.0).color(MUTED()));
            ui.add_space(14.0);
            ui.horizontal(|ui| {
                if running {
                    if btn(ui, "Stop game", Kind::Stop, true, egui::vec2(160.0, 46.0)).clicked() {
                        stop = id.clone();
                    }
                } else if busy {
                    btn(ui, "Setting up…", Kind::Ghost, false, egui::vec2(160.0, 46.0));
                } else if btn(ui, "Play", Kind::Primary, signed_in, egui::vec2(160.0, 46.0)).clicked() {
                    play = true;
                }
                if id.is_some() && btn(ui, "Game log", Kind::Ghost, true, egui::vec2(110.0, 46.0)).clicked() {
                    log = id.clone();
                }
                if btn(ui, "Back to Launcher", Kind::Ghost, true, egui::vec2(170.0, 46.0)).clicked() {
                    go_launcher = true;
                }
            });
            if busy {
                ui.add_space(12.0);
                ui.label(med(if phase.is_empty() { "Getting ready" } else { phase.as_str() }, 13.0));
                progress(ui, done, total);
                ui.ctx().request_repaint_after(Duration::from_millis(120));
            } else if !err.is_empty() {
                ui.add_space(10.0);
                ui.label(reg(&err, 13.0).color(danger_soft()));
            } else if !signed_in {
                ui.add_space(10.0);
                hint(ui, "Sign in on the Account page to play.");
            } else if id.is_none() {
                ui.add_space(10.0);
                hint(ui, "The first launch downloads Minecraft, Java and Fabric, so it takes a few minutes.");
            }
        });
        ui.add_space(16.0);

        // --- the mods folder ---
        panel(ui, w, false, |ui| {
            ui.horizontal(|ui| {
                panel_title(ui, "Mods", false);
                if let Some(s) = &sync {
                    tag(ui, &format!("{}", s.names.len()), overlay(0.07), MUTED());
                }
            });
            ui.add_space(4.0);
            match &sync {
                None => hint(ui, "Looking at the mods folder…"),
                Some(s) if s.names.is_empty() => {
                    hint(ui, "The mods folder is empty. Add .jar files to it and they show up here and in the game.");
                }
                Some(s) => {
                    for n in s.names.iter().take(SHOW_MODS) {
                        ui.label(reg(format!("•  {}", n), 13.5));
                    }
                    if s.names.len() > SHOW_MODS {
                        hint(ui, &format!("and {} more", s.names.len() - SHOW_MODS));
                    }
                }
            }
            if let Some(s) = &sync {
                ui.add_space(8.0);
                let col = if s.warn { AMBER() } else { MUTED() };
                ui.label(reg(format!("{}  Checked {}.", s.note, ago(s.at.elapsed().as_secs())), 12.5).color(col));
            }
            ui.add_space(12.0);
            ui.horizontal_wrapped(|ui| {
                if btn_small(ui, "Check now", Kind::Ghost, true, egui::vec2(110.0, 34.0)).clicked() {
                    check = true;
                }
                if btn_small(ui, "Open mods folder", Kind::Ghost, true, egui::vec2(150.0, 34.0)).clicked() {
                    open_local = true;
                }
                if blitzclient::github_folder_url().is_some() && btn_small(ui, "Open folder on GitHub", Kind::Ghost, true, egui::vec2(170.0, 34.0)).clicked() {
                    open_github = true;
                }
            });
            ui.add_space(6.0);
            hint(ui, &format!("Mods are updated by themselves: every time you press Play, and every few minutes while this is open and the game is closed. Put a minecraft-version.txt ({}) in the folder to change the Minecraft version.", blitzclient::MC));
        });
    });
    ui.add_space(24.0);

    if play {
        // the Client has its own "open the game log" switch (not the Launcher's)
        if cx.snap.settings.client_console_on_launch {
            if let Some(i) = id.clone() {
                cx.st.console_id = i.clone();
                cx.h.set_console(&i);
                cx.st.view = View::Console;
            }
        }
        cx.h.act(|app| app.launch_client());
    }
    if check {
        cx.st.client.check_now = true;
    }
    if open_local {
        crate::util::open_folder(&cx.h.app.client_mods_dir());
    }
    if open_github {
        if let Some(u) = blitzclient::github_folder_url() {
            crate::util::open_url(&u);
        }
    }
    if let Some(i) = log {
        cx.st.console_id = i.clone();
        cx.h.set_console(&i);
        cx.st.view = View::Console;
    }
    if let Some(i) = stop {
        cx.h.act(move |app| {
            app.stop(&i);
            Ok(())
        });
    }
    if go_launcher {
        set_mode(cx, Mode::Launcher);
    }
}
