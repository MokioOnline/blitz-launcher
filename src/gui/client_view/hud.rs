//! HUD editor: drag modules around a live preview of the game screen.

use eframe::egui::{self, Ui};

use super::data::*;
use super::modules::module_settings;
use super::preview::hud_preview;
use super::ui::*;
use super::ClientState;
use crate::gui::theme::*;
use crate::gui::widgets::*;
use crate::gui::Cx;

pub fn draw(ui: &mut Ui, cx: &mut Cx) {
    page_header(ui, "HUD editor", "Drag a module to move it. Click one to fine-tune it on the right.");
    let ClientState { store, ux } = &mut cx.st.client;
    let cfg = store.cfg_mut();
    let w = ui.available_width();
    let wide = w >= 860.0;
    let gap = 16.0;
    let side_w = 340.0;
    let pw = if wide { w - side_w - gap } else { w };

    // selection must be an enabled HUD module
    if let Some(s) = &ux.hud_sel {
        let ok = def(s).map(|d| d.hud).unwrap_or(false) && cfg.modules.get(s).map(|m| m.enabled).unwrap_or(false);
        if !ok {
            ux.hud_sel = None;
        }
    }

    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing = egui::vec2(gap, gap);
        ui.allocate_ui_with_layout(egui::vec2(pw, 0.0), egui::Layout::top_down(egui::Align::Min), |ui| {
            ui.set_width(pw);
            hud_preview(ui, pw, cfg, &mut ux.hud_sel, true);
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = egui::vec2(8.0, 8.0);
                let mut snap = cfg.appearance.snap_grid;
                if chip(ui, "Snap to grid", snap) {
                    snap = !snap;
                    cfg.appearance.snap_grid = snap;
                }
                let mut g = cfg.appearance.show_guides;
                if chip(ui, "Centre guides", g) {
                    g = !g;
                    cfg.appearance.show_guides = g;
                }
                if chip(ui, "Reset positions", false) {
                    for d in MODULES.iter().filter(|d| d.hud) {
                        if let Some(m) = cfg.modules.get_mut(d.id) {
                            m.x = d.x;
                            m.y = d.y;
                        }
                    }
                }
            });
            if !wide {
                ui.add_space(6.0);
                side(ui, cfg, &mut ux.hud_sel, pw);
            }
        });
        if wide {
            ui.allocate_ui_with_layout(egui::vec2(side_w, 0.0), egui::Layout::top_down(egui::Align::Min), |ui| {
                ui.set_width(side_w);
                side(ui, cfg, &mut ux.hud_sel, side_w);
            });
        }
    });
}

fn side(ui: &mut Ui, cfg: &mut Config, sel: &mut Option<String>, w: f32) {
    if let Some(id) = sel.clone() {
        if let (Some(d), Some(mc)) = (def(&id), cfg.modules.get_mut(&id)) {
            panel(ui, w, false, |ui| {
                module_settings(ui, mc, d);
            });
            return;
        }
    }
    panel(ui, w, false, |ui| {
        panel_title(ui, "On your HUD", false);
        ui.add_space(2.0);
        hint(ui, "Click a module in the preview to edit it. Add or remove modules here.");
        ui.add_space(6.0);
        for d in MODULES.iter().filter(|d| d.hud) {
            let Some(mc) = cfg.modules.get_mut(d.id) else { continue };
            ui.horizontal(|ui| {
                ui.set_min_height(30.0);
                ui.label(med(d.name, 13.5).color(if mc.enabled { TEXT } else { MUTED }));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    toggle(ui, &mut mc.enabled);
                });
            });
        }
    });
}
