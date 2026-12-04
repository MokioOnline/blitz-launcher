//! Crosshair builder with a live, zoomable preview.

use eframe::egui::{self, Sense, Stroke, Ui};

use super::data::*;
use super::preview::paint_crosshair;
use super::ui::*;
use super::ClientState;
use crate::gui::theme::*;
use crate::gui::widgets::*;
use crate::gui::Cx;

const BGS: [&str; 5] = ["Sky", "Grass", "Dark", "Light", "Checker"];

pub fn draw(ui: &mut Ui, cx: &mut Cx) {
    page_header(ui, "Crosshair", "Design your own and see it on different backgrounds.");
    let ClientState { store, ux } = &mut cx.st.client;
    let cfg = store.cfg_mut();
    let w = ui.available_width();
    let wide = w >= 860.0;
    let gap = 16.0;
    let pw = if wide { 330.0 } else { w };
    let cw = if wide { w - pw - gap } else { w };

    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing = egui::vec2(gap, gap);
        ui.allocate_ui_with_layout(egui::vec2(pw, 0.0), egui::Layout::top_down(egui::Align::Min), |ui| {
            ui.set_width(pw);
            preview_panel(ui, cfg, ux, pw);
        });
        ui.allocate_ui_with_layout(egui::vec2(cw, 0.0), egui::Layout::top_down(egui::Align::Min), |ui| {
            ui.set_width(cw);
            controls(ui, &mut cfg.crosshair, cw);
        });
    });
}

fn preview_panel(ui: &mut Ui, cfg: &mut Config, ux: &mut super::Ux, w: f32) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(w, w * 0.8), Sense::hover());
    let p = ui.painter_at(rect);
    match ux.cross_bg {
        0 => {
            p.rect_filled(rect, 14.0, rgb(0x6fb0ea));
            p.rect_filled(egui::Rect::from_min_max(egui::pos2(rect.left(), rect.center().y + 24.0), rect.max), 0.0, rgb(0x57a046));
        }
        1 => {
            p.rect_filled(rect, 14.0, rgb(0x4e9a3c));
        }
        2 => {
            p.rect_filled(rect, 14.0, rgb(0x0d0d14));
        }
        3 => {
            p.rect_filled(rect, 14.0, rgb(0xf0f0f4));
        }
        _ => {
            p.rect_filled(rect, 14.0, rgb(0x2a2a30));
            let c = 16.0;
            let (mut y, mut r) = (rect.top(), 0);
            while y < rect.bottom() {
                let (mut x, mut col) = (rect.left(), 0);
                while x < rect.right() {
                    if (r + col) % 2 == 0 {
                        p.rect_filled(egui::Rect::from_min_size(egui::pos2(x, y), egui::vec2(c, c)), 0.0, rgb(0x3a3a44));
                    }
                    x += c;
                    col += 1;
                }
                y += c;
                r += 1;
            }
        }
    }
    p.rect_stroke(rect, 14.0, Stroke::new(1.0_f32, LINE));
    let t = ui.input(|i| i.time);
    let spread = if ux.cross_anim { ((t * 2.2).sin() * 0.5 + 0.5) as f32 } else { 0.0 };
    let hit = ux.cross_hit && ((t * 1.6) % 1.0) < 0.25;
    if ux.cross_anim || ux.cross_hit {
        ui.ctx().request_repaint();
    }
    let zoom = if ux.cross_zoom { 4.0 } else { 2.0 };
    paint_crosshair(&p, rect.center(), &cfg.crosshair, zoom, spread, hit);
    // actual size inset
    let inset = egui::Rect::from_min_size(rect.left_bottom() + egui::vec2(10.0, -58.0), egui::vec2(48.0, 48.0));
    p.rect_filled(inset, 8.0, egui::Color32::from_black_alpha(150));
    paint_crosshair(&p, inset.center(), &cfg.crosshair, 1.0, spread, hit);
    p.text(inset.right_center() + egui::vec2(8.0, 0.0), egui::Align2::LEFT_CENTER, "Actual size", font_reg(11.0), egui::Color32::from_white_alpha(170));

    ui.add_space(4.0);
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = egui::vec2(8.0, 8.0);
        for (i, n) in BGS.iter().enumerate() {
            if chip(ui, n, ux.cross_bg == i) {
                ux.cross_bg = i;
            }
        }
    });
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = egui::vec2(8.0, 8.0);
        if chip(ui, "Zoom in", ux.cross_zoom) {
            ux.cross_zoom = !ux.cross_zoom;
        }
        if chip(ui, "Animate spread", ux.cross_anim) {
            ux.cross_anim = !ux.cross_anim;
        }
        if chip(ui, "Simulate hits", ux.cross_hit) {
            ux.cross_hit = !ux.cross_hit;
        }
    });
    if btn(ui, "Reset crosshair", Kind::Ghost, true, egui::vec2(w, 38.0)).clicked() {
        cfg.crosshair = Crosshair::default();
    }
}

fn controls(ui: &mut Ui, ch: &mut Crosshair, w: f32) {
    panel(ui, w, false, |ui| {
        ui.spacing_mut().item_spacing = egui::vec2(10.0, 8.0);
        toggle_row(ui, "Custom crosshair", "Turn off to use the game's own.", &mut ch.enabled);
        divider(ui);
        section(ui, "Shape");
        choice_row(ui, "Style", "", &mut ch.style, &CROSS_STYLES);
        slider_row(ui, "Size", "", &mut ch.size, 1.0..=30.0, " px", 1);
        slider_row(ui, "Thickness", "", &mut ch.thickness, 0.5..=6.0, " px", 1);
        slider_row(ui, "Gap", "", &mut ch.gap, 0.0..=16.0, " px", 1);
        if ch.style == 0 {
            toggle_row(ui, "T shape", "Drop the top arm.", &mut ch.t_shape);
        }
        if ch.style != 1 {
            toggle_row(ui, "Centre dot", "", &mut ch.center_dot);
        }
        if ch.style == 1 || ch.center_dot {
            slider_row(ui, "Dot size", "", &mut ch.dot_size, 1.0..=10.0, " px", 1);
        }
        divider(ui);
        section(ui, "Colour");
        color_row(ui, "Colour", "", &mut ch.color);
        slider_row(ui, "Opacity", "", &mut ch.opacity, 0.1..=1.0, "", 2);
        toggle_row(ui, "Outline", "Helps it stand out on any background.", &mut ch.outline);
        if ch.outline {
            color_row(ui, "Outline colour", "", &mut ch.outline_color);
            slider_row(ui, "Outline width", "", &mut ch.outline_width, 0.3..=3.0, " px", 1);
        }
        divider(ui);
        section(ui, "Behaviour");
        toggle_row(ui, "Dynamic spread", "Opens up while you move.", &mut ch.dynamic);
        if ch.dynamic {
            slider_row(ui, "Spread amount", "", &mut ch.dynamic_amount, 1.0..=16.0, " px", 1);
        }
        toggle_row(ui, "Flash on hit", "", &mut ch.hit_flash);
        if ch.hit_flash {
            color_row(ui, "Hit colour", "", &mut ch.hit_color);
        }
        toggle_row(ui, "Hide in third person", "", &mut ch.hide_third_person);
    });
}
