//! Modules page: a searchable list on the left, every setting of the chosen module on the right.

use eframe::egui::{self, Sense, Stroke, Ui};

use super::data::*;
use super::ui::*;
use super::ClientState;
use crate::blitzclient;
use crate::gui::theme::*;
use crate::gui::widgets::*;
use crate::gui::Cx;

pub fn draw(ui: &mut Ui, cx: &mut Cx) {
    page_header(ui, "Modules", "Turn modules on and tune every detail of each one.");
    let ClientState { store, ux } = &mut cx.st.client;
    let cfg = store.cfg_mut();
    if def(&ux.sel_module).is_none() {
        ux.sel_module = MODULES[0].id.to_string();
    }
    let w = ui.available_width();
    let wide = w >= 860.0;
    let gap = 16.0;
    let lw = if wide { ((w - gap) * 0.50).floor() } else { w };
    let rw = if wide { w - gap - lw } else { w };

    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing = egui::vec2(gap, gap);
        ui.allocate_ui_with_layout(egui::vec2(lw, 0.0), egui::Layout::top_down(egui::Align::Min), |ui| {
            ui.set_width(lw);
            list(ui, cfg, ux, lw);
        });
        if wide {
            ui.allocate_ui_with_layout(egui::vec2(rw, 0.0), egui::Layout::top_down(egui::Align::Min), |ui| {
                ui.set_width(rw);
                detail(ui, cfg, &ux.sel_module.clone(), rw);
            });
        }
    });
    if !wide {
        ui.add_space(10.0);
        detail(ui, cfg, &ux.sel_module.clone(), rw);
    }
}

fn list(ui: &mut Ui, cfg: &mut Config, ux: &mut super::Ux, w: f32) {
    ui.spacing_mut().item_spacing = egui::vec2(8.0, 8.0);
    field(ui, &mut ux.search, "Search modules", w);
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        if chip(ui, "All", ux.cat == 0) {
            ux.cat = 0;
        }
        for (i, c) in CATS.iter().enumerate() {
            if chip(ui, c, ux.cat == i + 1) {
                ux.cat = i + 1;
            }
        }
    });
    let q = ux.search.trim().to_lowercase();
    let mut shown = 0;
    for d in MODULES.iter() {
        if ux.cat != 0 && d.cat != ux.cat - 1 {
            continue;
        }
        if !q.is_empty() && !d.name.to_lowercase().contains(&q) && !d.desc.to_lowercase().contains(&q) {
            continue;
        }
        shown += 1;
        let Some(mc) = cfg.modules.get_mut(d.id) else { continue };
        let selected = ux.sel_module == d.id;
        let (rect, resp) = ui.allocate_exact_size(egui::vec2(w, 60.0), Sense::click());
        let p = ui.painter().clone();
        p.rect_filled(rect, 14.0, if selected { rgb(0x16153a) } else { PANEL });
        let border = if selected { acc() } else if resp.hovered() { rgb(0x4a45a0) } else { LINE };
        p.rect_stroke(rect, 14.0, Stroke::new(1.0_f32, border));
        let tag_col = if mc.enabled { acc() } else { MUTED };
        p.circle_filled(egui::pos2(rect.left() + 18.0, rect.center().y), 4.0, tag_col);
        let name = fit(ui, d.name, font_bold(14.5), w - 130.0);
        p.text(egui::pos2(rect.left() + 34.0, rect.top() + 21.0), egui::Align2::LEFT_CENTER, name, font_bold(14.5), TEXT);
        if !blitzclient::in_game(d.id) {
            p.text(egui::pos2(rect.right() - 70.0, rect.center().y), egui::Align2::RIGHT_CENTER, "planned", font_med(11.5), AMBER);
        }
        let desc = fit(ui, d.desc, font_reg(12.0), w - 130.0);
        p.text(egui::pos2(rect.left() + 34.0, rect.top() + 40.0), egui::Align2::LEFT_CENTER, desc, font_reg(12.0), MUTED);
        if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
            ux.sel_module = d.id.to_string();
        }
        let trect = egui::Rect::from_min_size(egui::pos2(rect.right() - 58.0, rect.center().y - 12.0), egui::vec2(42.0, 24.0));
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(trect));
        toggle(&mut child, &mut mc.enabled);
    }
    if shown == 0 {
        ui.add_space(10.0);
        ui.label(reg("No module matches that search.", 13.0).color(MUTED));
    }
}

fn detail(ui: &mut Ui, cfg: &mut Config, id: &str, w: f32) {
    let Some(d) = def(id) else { return };
    let Some(mc) = cfg.modules.get_mut(id) else { return };
    panel(ui, w, false, |ui| {
        module_settings(ui, mc, d);
    });
}

/// Every setting of one module. Used by the Modules page and the HUD editor.
pub fn module_settings(ui: &mut Ui, mc: &mut ModuleCfg, d: &ModuleDef) -> bool {
    let mut changed = false;
    ui.spacing_mut().item_spacing = egui::vec2(10.0, 8.0);
    ui.horizontal(|ui| {
        ui.label(bold(d.name, 20.0));
        tag(ui, CATS[d.cat], with_alpha(acc(), 0.16), acc());
        if !blitzclient::in_game(d.id) {
            tag(ui, "Not in game yet", rgba(0xffc857, 0.16), AMBER);
        }
    });
    ui.label(reg(d.desc, 13.0).color(MUTED));
    if !blitzclient::in_game(d.id) {
        ui.label(reg("You can set this up now; it takes effect once the client supports it.", 12.0).color(MUTED));
    }
    ui.add_space(2.0);
    changed |= toggle_row(ui, "Enabled", "", &mut mc.enabled);

    if d.hud {
        divider(ui);
        section(ui, "Look");
        changed |= slider_row(ui, "Size", "", &mut mc.scale, 0.5..=3.0, "x", 2);
        changed |= slider_row(ui, "Opacity", "", &mut mc.opacity, 0.1..=1.0, "", 2);
        changed |= toggle_row(ui, "Custom text colour", "Otherwise the global colour is used.", &mut mc.custom_color);
        if mc.custom_color {
            changed |= color_row(ui, "Text colour", "", &mut mc.color);
        }
        changed |= choice_row(ui, "Background", "", &mut mc.bg, &["Global", "On", "Off"]);
        changed |= choice_row(ui, "Text shadow", "", &mut mc.shadow, &["Global", "On", "Off"]);

        divider(ui);
        section(ui, "Position");
        let mut x = mc.x * 100.0;
        let mut y = mc.y * 100.0;
        if slider_row(ui, "Horizontal", "", &mut x, 0.0..=100.0, "%", 0) {
            mc.x = x / 100.0;
            changed = true;
        }
        if slider_row(ui, "Vertical", "", &mut y, 0.0..=100.0, "%", 0) {
            mc.y = y / 100.0;
            changed = true;
        }
        row(ui, "Snap to corner", "Jump to a screen position.", |ui| {
            let (rect, _) = ui.allocate_exact_size(egui::vec2(66.0, 66.0), Sense::hover());
            for r in 0..3 {
                for c in 0..3 {
                    let cell = egui::Rect::from_min_size(rect.min + egui::vec2(c as f32 * 23.0, r as f32 * 23.0), egui::vec2(20.0, 20.0));
                    let resp = ui.interact(cell, ui.id().with(("anchor", r, c)), Sense::click());
                    let fill = if resp.hovered() { with_alpha(acc(), 0.5) } else { PANEL2 };
                    ui.painter().rect_filled(cell, 5.0, fill);
                    ui.painter().rect_stroke(cell, 5.0, Stroke::new(1.0_f32, LINE));
                    if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                        mc.x = [0.02, 0.44, 0.88][c];
                        mc.y = [0.03, 0.46, 0.88][r];
                        changed = true;
                    }
                }
            }
        });
    } else if d.has_color {
        divider(ui);
        section(ui, "Colour");
        changed |= color_row(ui, "Colour", "", &mut mc.color);
    }

    if !d.opts.is_empty() {
        divider(ui);
        section(ui, "Options");
        for o in d.opts {
            let cur = mc.opt(d.id, o.key);
            match o.kind {
                OptKind::Toggle(_) => {
                    let mut b = cur > 0.5;
                    if toggle_row(ui, o.label, "", &mut b) {
                        mc.opts.insert(o.key.to_string(), b as u8 as f32);
                        changed = true;
                    }
                }
                OptKind::Choice(items, _) => {
                    let mut i = cur.round().max(0.0) as usize;
                    if choice_row(ui, o.label, "", &mut i, items) {
                        mc.opts.insert(o.key.to_string(), i as f32);
                        changed = true;
                    }
                }
                OptKind::Slider(lo, hi, _) => {
                    let mut v = cur;
                    let dec = if hi - lo <= 10.0 { 2 } else { 0 };
                    if slider_row(ui, o.label, "", &mut v, lo..=hi, "", dec) {
                        mc.opts.insert(o.key.to_string(), v);
                        changed = true;
                    }
                }
            }
        }
    }

    ui.add_space(6.0);
    if btn(ui, "Reset this module", Kind::Ghost, true, egui::vec2(170.0, 36.0)).clicked() {
        *mc = ModuleCfg::for_def(d);
        changed = true;
    }
    changed
}
