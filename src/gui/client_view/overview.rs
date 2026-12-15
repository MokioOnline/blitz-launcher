//! Overview: where you are, quick toggles and shortcuts to every settings page.

use eframe::egui::{self, Color32, Margin, Sense, Stroke, Ui};

use super::data::*;
use super::ui::*;
use super::{ClientState, ClientTab};
use crate::gui::theme::*;
use crate::gui::widgets::*;
use crate::blitzclient;
use crate::gui::{Cx, Mode};

pub fn draw(ui: &mut Ui, cx: &mut Cx) {
    page_header(ui, "Blitz Client", "A lightweight in-game client with the tools you actually use.");
    let mut go_launcher = false;
    let mut goto: Option<ClientTab> = None;
    let mut play: Option<String> = None;
    let mut stop: Option<String> = None;
    let mut log: Option<String> = None;
    // where the game is: the "Blitz Client" instance, if it exists yet
    let ci = cx.snap.client.clone();
    let play_state = PlayState {
        state: ci.as_ref().map(|v| v.status.state.clone()).unwrap_or_else(|| "idle".into()),
        phase: ci.as_ref().map(|v| v.status.phase.clone()).unwrap_or_default(),
        done: ci.as_ref().map(|v| v.status.done).unwrap_or(0),
        total: ci.as_ref().map(|v| v.status.total).unwrap_or(0),
        err: ci.as_ref().map(|v| v.status.err.clone()).unwrap_or_default(),
        id: ci.as_ref().map(|v| v.inst.id.clone()),
        busy_setup: blitzclient::launching(),
        signed_in: cx.h.app.signed_in(),
        optimization: optimization_summary(&cx.st.client.ux.opt_report),
    };
    {
        let ClientState { store, ux } = &mut cx.st.client;
        let w = ui.available_width();
        let cw = w.min(860.0);
        centered(ui, cw, |ui, w| {
            let json = serde_json::to_string_pretty(store.cfg()).unwrap_or_default();
            hero(ui, w, &play_state, &json, &mut play, &mut stop, &mut log, &mut goto, &mut go_launcher);
            ui.add_space(16.0);

            // stats
            let cfg = store.cfg();
            let gap = 14.0;
            let sw = ((w - gap * 3.0) / 4.0).floor();
            let live_on = blitzclient::IN_GAME.iter().filter(|id| cfg.modules.get(**id).map(|m| m.enabled).unwrap_or(false)).count();
            let vals = [
                ("Modules on", format!("{} / {}", live_on, blitzclient::IN_GAME.len()), GREEN),
                ("Profile", store.profiles[store.active].name.clone(), acc()),
                ("FPS limit", FPS_CAPS[cfg.perf.fps_cap.min(7)].to_string(), AMBER),
                ("Crosshair", if cfg.crosshair.enabled { CROSS_STYLES[cfg.crosshair.style.min(4)].to_string() } else { "Off".into() }, ACCENT),
            ];
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                for (t, v, c) in vals.iter() {
                    stat(ui, sw, t, v, *c);
                }
            });
            ui.add_space(16.0);

            // shortcuts
            ui.label(bold("Customise", 17.0));
            ui.add_space(2.0);
            let cards = [
                (ClientTab::Modules, "mods", "Modules", "Turn on tools, tune each one"),
                (ClientTab::Hud, "hud", "HUD editor", "Drag everything into place"),
                (ClientTab::Crosshair, "crosshair", "Crosshair", "Build your own, live preview"),
                (ClientTab::Appearance, "palette", "Appearance", "Colours, fonts and boxes"),
                (ClientTab::Controls, "keys", "Controls", "Rebind keys, mouse options"),
                (ClientTab::Performance, "gauge", "Performance", "FPS, distance and quality"),
            ];
            let cw3 = ((w - 28.0) / 3.0).floor();
            for chunk in cards.chunks(3) {
                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = 14.0;
                    for (tab, ic, title, desc) in chunk {
                        if shortcut_card(ui, cw3, ic, title, desc) {
                            goto = Some(*tab);
                        }
                    }
                });
            }
            ui.add_space(16.0);

            // quick toggles
            let cfg = store.cfg_mut();
            panel(ui, w, false, |ui| {
                ui.spacing_mut().item_spacing = egui::vec2(10.0, 8.0);
                panel_title(ui, "Quick toggles", false);
                for id in ["fps", "cps", "keystrokes", "coords", "zoom", "sprint"] {
                    let Some(d) = def(id) else { continue };
                    if let Some(mc) = cfg.modules.get_mut(id) {
                        toggle_row(ui, d.name, d.desc, &mut mc.enabled);
                    }
                }
            });
            ui.add_space(14.0);

            // reset
            let now = ui.input(|i| i.time);
            let armed = ux.reset_armed.map(|t| now - t < 4.0).unwrap_or(false);
            ui.horizontal(|ui| {
                let label = if armed { "Click again to reset everything" } else { "Reset this profile" };
                if btn(ui, label, Kind::Danger, true, egui::vec2(250.0, 40.0)).clicked() {
                    if armed {
                        *store.cfg_mut() = Config::default();
                        ux.reset_armed = None;
                    } else {
                        ux.reset_armed = Some(now);
                    }
                }
                if armed {
                    ui.ctx().request_repaint_after(std::time::Duration::from_millis(500));
                }
                hint(ui, "Only the active profile is affected.");
            });
        });
    }
    if let Some(json) = play {
        cx.h.act(move |app| app.launch_client(&json));
    }
    if let Some(id) = log {
        cx.st.console_id = id.clone();
        cx.h.set_console(&id);
        cx.st.view = crate::gui::View::Console;
    }
    if let Some(id) = stop {
        cx.h.act(move |app| {
            app.stop(&id);
            Ok(())
        });
    }
    if let Some(t) = goto {
        cx.st.client.ux.tab = t;
    }
    if go_launcher {
        super::set_mode(cx, Mode::Launcher);
    }
}

struct PlayState {
    state: String,
    phase: String,
    done: usize,
    total: usize,
    err: String,
    id: Option<String>,
    busy_setup: bool,
    signed_in: bool,
    optimization: String,
}

#[allow(clippy::too_many_arguments)]
fn hero(ui: &mut Ui, w: f32, ps: &PlayState, json: &str, play: &mut Option<String>, stop: &mut Option<String>, log: &mut Option<String>, goto: &mut Option<ClientTab>, go_launcher: &mut bool) {
    let top = ui.cursor().top();
    let running = ps.state == "running";
    let busy = ps.busy_setup || ps.state == "installing";
    let resp = egui::Frame::none()
        .fill(PANEL)
        .rounding(20.0)
        .stroke(Stroke::new(1.0_f32, LINE))
        .inner_margin(Margin::same(26.0))
        .show(ui, |ui| {
            ui.set_width((w - 54.0).max(100.0));
            ui.horizontal(|ui| {
                tag(ui, "BETA", with_alpha(acc(), 0.16), acc());
                tag(ui, &format!("Minecraft {}", blitzclient::MC), rgba(0x8b5cf6, 0.18), ACCENT);
                if running {
                    tag(ui, "RUNNING", rgba(0x59e0a0, 0.18), GREEN);
                }
            });
            ui.add_space(8.0);
            ui.label(bold("Play with Blitz Client", 26.0));
            ui.add_space(2.0);
            ui.label(
                reg(
                    "Launches Minecraft with the Blitz Client mod: your HUD, crosshair and zoom, and an in-game menu \
                     (default key Insert) to switch modules on and off. Fine-tuning lives here in the launcher.",
                    14.0,
                )
                .color(MUTED),
            );
            ui.add_space(14.0);
            ui.horizontal(|ui| {
                if running {
                    if btn(ui, "Stop game", Kind::Danger, true, egui::vec2(160.0, 44.0)).clicked() {
                        *stop = ps.id.clone();
                    }
                } else if busy {
                    btn(ui, "Setting up…", Kind::Ghost, false, egui::vec2(160.0, 44.0));
                } else if abtn(ui, "Play", Kind::Primary, egui::vec2(160.0, 44.0)).clicked() {
                    *play = Some(json.to_string());
                }
                if btn(ui, "Edit my HUD", Kind::Ghost, true, egui::vec2(140.0, 44.0)).clicked() {
                    *goto = Some(ClientTab::Hud);
                }
                if btn(ui, "Back to Launcher", Kind::Ghost, true, egui::vec2(170.0, 44.0)).clicked() {
                    *go_launcher = true;
                }
                if ps.id.is_some() && btn(ui, "Game log", Kind::Ghost, true, egui::vec2(110.0, 44.0)).clicked() {
                    *log = ps.id.clone();
                }
            });
            // what is happening right now
            if busy {
                ui.add_space(12.0);
                let phase = if ps.phase.is_empty() { "Getting ready" } else { ps.phase.as_str() };
                ui.label(med(phase, 13.0).color(TEXT));
                let frac = if ps.total > 0 { (ps.done as f32 / ps.total as f32).clamp(0.0, 1.0) } else { 0.0 };
                let (r, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 6.0), Sense::hover());
                ui.painter().rect_filled(r, 3.0, FIELD_BG);
                let fill = if ps.total > 0 {
                    egui::Rect::from_min_size(r.min, egui::vec2(r.width() * frac, r.height()))
                } else {
                    // no known total: a bar that sweeps back and forth
                    let t = (ui.input(|i| i.time) * 0.8).sin() as f32 * 0.5 + 0.5;
                    egui::Rect::from_min_size(egui::pos2(r.left() + (r.width() - 90.0).max(0.0) * t, r.top()), egui::vec2(90.0_f32.min(r.width()), r.height()))
                };
                ui.painter().rect_filled(fill, 3.0, acc());
                ui.ctx().request_repaint_after(std::time::Duration::from_millis(120));
            } else if !ps.err.is_empty() {
                ui.add_space(10.0);
                ui.label(reg(&ps.err, 13.0).color(rgb(0xff7b96)));
            } else if !ps.signed_in {
                ui.add_space(10.0);
                hint(ui, "Sign in on the Account page to play.");
            } else if ps.id.is_none() {
                ui.add_space(10.0);
                hint(ui, "The first launch downloads Minecraft, Java, Fabric and the optimization mods, so it takes a few minutes.");
            }
            if !busy && ps.err.is_empty() && !ps.optimization.is_empty() {
                ui.add_space(6.0);
                hint(ui, &ps.optimization);
            }
        });
    let r = resp.response.rect;
    let n = 64;
    let sw = (r.width() - 40.0) / n as f32;
    for i in 0..n {
        let t = (i as f32 + 0.5) / n as f32;
        let col = if t < 0.5 { lerp(RED, VIOLET, t * 2.0) } else { lerp(VIOLET, BLUE, (t - 0.5) * 2.0) };
        let seg = egui::Rect::from_min_size(egui::pos2(r.left() + 20.0 + sw * i as f32, top), egui::vec2(sw + 0.6, 2.5));
        ui.painter().rect_filled(seg, 0.0, col);
    }
}

/// One line about how the last launch went: first anything that was left out, then the mod counts.
fn optimization_summary(report: &[blitzclient::OptStatus]) -> String {
    if report.is_empty() {
        return String::new();
    }
    let unavailable = |key: &str| report.iter().any(|r| r.key == key && r.state == "unavailable");
    if unavailable("fabric-api") {
        return "Started as plain Fabric: Fabric API could not be installed, so the Blitz mod and optimization mods were left out. Check your connection and press Play again.".to_string();
    }
    if unavailable("blitzclient") {
        return "Started without the Blitz Client mod (its file is not available yet), so the in-game HUD and menu are missing. Optimization mods still apply.".to_string();
    }
    let mods = || report.iter().filter(|r| r.key != "blitzclient" && r.key != "fabric-api");
    let ready = mods().filter(|r| r.state == "installed").count();
    let missing = mods().filter(|r| r.state == "unavailable").count();
    if ready == 0 && missing == 0 {
        return "Optimization mods are off.".to_string();
    }
    if missing == 0 {
        format!("{} optimization mods ready.", ready)
    } else {
        format!("{} optimization mods ready; {} not available for Minecraft {} (see Performance).", ready, missing, blitzclient::MC)
    }
}

fn stat(ui: &mut Ui, w: f32, title: &str, value: &str, col: Color32) {
    ui.allocate_ui_with_layout(egui::vec2(w, 0.0), egui::Layout::top_down(egui::Align::Min), |ui| {
        egui::Frame::none()
            .fill(PANEL)
            .rounding(16.0)
            .stroke(Stroke::new(1.0_f32, LINE))
            .inner_margin(Margin::same(14.0))
            .show(ui, |ui| {
                ui.set_width(w - 28.0);
                ui.spacing_mut().item_spacing.y = 4.0;
                ui.label(reg(title, 12.0).color(MUTED));
                let v = fit(ui, value, font_bold(19.0), w - 28.0);
                ui.label(bold(v, 19.0).color(col));
            });
    });
}

fn shortcut_card(ui: &mut Ui, w: f32, ic: &str, title: &str, desc: &str) -> bool {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(w, 78.0), Sense::click());
    let hov = resp.hovered();
    let p = ui.painter();
    p.rect_filled(rect, 16.0, if hov { rgb(0x16153a) } else { PANEL });
    p.rect_stroke(rect, 16.0, Stroke::new(1.0_f32, if hov { acc() } else { LINE }));
    let badge = egui::Rect::from_min_size(rect.min + egui::vec2(14.0, 17.0), egui::vec2(44.0, 44.0));
    p.rect_filled(badge, 12.0, with_alpha(acc(), 0.16));
    icon(p, ic, badge.left() + 12.0, badge.top() + 12.0, acc());
    p.text(rect.min + egui::vec2(70.0, 28.0), egui::Align2::LEFT_CENTER, title, font_bold(15.0), TEXT);
    let d = fit(ui, desc, font_reg(12.0), w - 84.0);
    ui.painter().text(rect.min + egui::vec2(70.0, 50.0), egui::Align2::LEFT_CENTER, d, font_reg(12.0), MUTED);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}
