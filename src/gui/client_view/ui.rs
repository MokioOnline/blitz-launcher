//! Small widgets shared by the client pages. They follow the client accent colour.

use std::ops::RangeInclusive;
use std::sync::atomic::{AtomicU32, Ordering};

use eframe::egui::{self, Align, Color32, Id, Layout, Response, Sense, Stroke, Ui};

use super::data::Rgb;
use crate::gui::theme::*;
use crate::gui::widgets::*;

static ACC: AtomicU32 = AtomicU32::new(0x00f0345f);

/// Set the client accent for this frame (called once per frame from the shell).
pub fn set_acc(c: Rgb) {
    ACC.store(((c[0] as u32) << 16) | ((c[1] as u32) << 8) | c[2] as u32, Ordering::Relaxed);
}

pub fn acc() -> Color32 {
    rgb(ACC.load(Ordering::Relaxed))
}

pub fn c32(c: Rgb) -> Color32 {
    Color32::from_rgb(c[0], c[1], c[2])
}

pub fn with_alpha(c: Color32, a: f32) -> Color32 {
    Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), (a.clamp(0.0, 1.0) * 255.0) as u8)
}

/// A rainbow colour that cycles with time.
pub fn chroma(t: f64, speed: f32) -> Color32 {
    let h = ((t * speed as f64 * 0.25) % 1.0) as f32;
    egui::ecolor::Hsva::new(h, 0.85, 1.0, 1.0).into()
}

/* ------------------------------------------------------------------ */
/* Rows                                                                */
/* ------------------------------------------------------------------ */

/// A label (with optional grey description) on the left and a control on the right,
/// both centred on the same line.
pub fn row(ui: &mut Ui, title: &str, desc: &str, add: impl FnOnce(&mut Ui)) {
    let total_w = ui.available_width();
    let lw = (total_w * 0.56).max(120.0).min(total_w);
    let title_g = ui.fonts(|f| f.layout(title.to_string(), font_med(14.0), TEXT, lw));
    let desc_g = if desc.is_empty() { None } else { Some(ui.fonts(|f| f.layout(desc.to_string(), font_reg(12.0), MUTED, lw))) };
    let text_h = title_g.size().y + desc_g.as_ref().map(|g| g.size().y + 1.0).unwrap_or(0.0);
    let h = text_h.max(34.0);
    let (rect, _) = ui.allocate_exact_size(egui::vec2(total_w, h), Sense::hover());
    let mut y = rect.top() + (h - text_h) / 2.0;
    let th = title_g.size().y;
    ui.painter().galley(egui::pos2(rect.left(), y), title_g, TEXT);
    y += th + 1.0;
    if let Some(g) = desc_g {
        ui.painter().galley(egui::pos2(rect.left(), y), g, MUTED);
    }
    let right = egui::Rect::from_min_max(egui::pos2(rect.left() + lw, rect.top()), rect.max);
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(right).layout(Layout::right_to_left(Align::Center)));
    add(&mut child);
}

pub fn toggle_row(ui: &mut Ui, title: &str, desc: &str, v: &mut bool) -> bool {
    let mut ch = false;
    row(ui, title, desc, |ui| ch = toggle(ui, v).changed());
    ch
}

pub fn slider_row(ui: &mut Ui, title: &str, desc: &str, v: &mut f32, range: RangeInclusive<f32>, suffix: &str, decimals: usize) -> bool {
    let mut ch = false;
    row(ui, title, desc, |ui| {
        ui.spacing_mut().slider_width = 150.0;
        ui.visuals_mut().selection.bg_fill = with_alpha(acc(), 0.75);
        let s = egui::Slider::new(v, range).suffix(suffix.to_string()).max_decimals(decimals).trailing_fill(true);
        ch = ui.add(s).changed();
    });
    ch
}

pub fn choice_row(ui: &mut Ui, title: &str, desc: &str, sel: &mut usize, labels: &[&str]) -> bool {
    let mut ch = false;
    row(ui, title, desc, |ui| ch = choice(ui, title, sel, labels));
    ch
}

pub fn color_row(ui: &mut Ui, title: &str, desc: &str, c: &mut Rgb) -> bool {
    let mut ch = false;
    row(ui, title, desc, |ui| ch = swatches(ui, c));
    ch
}

/// A heading for a group of settings.
pub fn section(ui: &mut Ui, title: &str) {
    ui.add_space(4.0);
    ui.label(bold(title, 15.0));
    ui.add_space(2.0);
}

pub fn divider(ui: &mut Ui) {
    let (r, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 1.0), Sense::hover());
    ui.painter().rect_filled(r, 0.0, with_alpha(LINE, 0.7));
}

/* ------------------------------------------------------------------ */
/* Controls                                                            */
/* ------------------------------------------------------------------ */

pub fn toggle(ui: &mut Ui, on: &mut bool) -> Response {
    let (rect, mut resp) = ui.allocate_exact_size(egui::vec2(42.0, 24.0), Sense::click());
    if resp.clicked() {
        *on = !*on;
        resp.mark_changed();
    }
    let t = ui.ctx().animate_bool_with_time(resp.id, *on, 0.15);
    let p = ui.painter();
    p.rect_filled(rect, 12.0, lerp(rgb(0x2a2852), acc(), t));
    let x = rect.left() + 12.0 + (rect.width() - 24.0) * t;
    p.circle_filled(egui::pos2(x, rect.center().y), 9.0, Color32::WHITE);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// A pill-shaped selector. Falls back to a drop-down when the labels would not fit.
pub fn choice(ui: &mut Ui, salt: &str, sel: &mut usize, labels: &[&str]) -> bool {
    if labels.is_empty() {
        return false;
    }
    *sel = (*sel).min(labels.len() - 1);
    let font = font_med(13.0);
    let widths: Vec<f32> = labels.iter().map(|l| text_width(ui, l, font.clone()) + 22.0).collect();
    let total: f32 = widths.iter().sum::<f32>() + 8.0;
    if total > 270.0 {
        let mut ch = false;
        egui::ComboBox::from_id_salt(Id::new(("combo", salt)))
            .selected_text(labels[*sel])
            .show_ui(ui, |ui| {
                for (i, l) in labels.iter().enumerate() {
                    if ui.selectable_value(sel, i, *l).changed() {
                        ch = true;
                    }
                }
            });
        return ch;
    }
    let (rect, _) = ui.allocate_exact_size(egui::vec2(total, 30.0), Sense::hover());
    let p = ui.painter().clone();
    p.rect_filled(rect, 11.0, FIELD_BG);
    p.rect_stroke(rect, 11.0, Stroke::new(1.0_f32, LINE));
    let mut x = rect.left() + 4.0;
    let mut changed = false;
    for (i, l) in labels.iter().enumerate() {
        let cell = egui::Rect::from_min_size(egui::pos2(x, rect.top() + 3.0), egui::vec2(widths[i], 24.0));
        x += widths[i];
        let resp = ui.interact(cell, ui.id().with(("seg", salt, i)), Sense::click());
        let on = *sel == i;
        if on {
            p.rect_filled(cell, 8.0, acc());
        } else if resp.hovered() {
            p.rect_filled(cell, 8.0, rgba(0xffffff, 0.07));
        }
        p.text(cell.center(), egui::Align2::CENTER_CENTER, *l, font.clone(), if on { Color32::WHITE } else { MUTED });
        if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() && !on {
            *sel = i;
            changed = true;
        }
    }
    changed
}

/// A filter chip.
pub fn chip(ui: &mut Ui, label: &str, active: bool) -> bool {
    let font = font_med(13.0);
    let w = text_width(ui, label, font.clone()) + 20.0;
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(w, 30.0), Sense::click());
    let p = ui.painter();
    if active {
        p.rect_filled(rect, 15.0, with_alpha(acc(), 0.22));
        p.rect_stroke(rect, 15.0, Stroke::new(1.0_f32, acc()));
    } else {
        p.rect_filled(rect, 15.0, if resp.hovered() { rgba(0xffffff, 0.08) } else { rgba(0xffffff, 0.04) });
        p.rect_stroke(rect, 15.0, Stroke::new(1.0_f32, LINE));
    }
    p.text(rect.center(), egui::Align2::CENTER_CENTER, label, font, if active { TEXT } else { MUTED });
    resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}

const PRESETS: [Rgb; 10] = [
    [255, 255, 255],
    [183, 156, 255],
    [79, 124, 255],
    [59, 224, 255],
    [89, 224, 160],
    [255, 200, 87],
    [255, 122, 59],
    [255, 59, 92],
    [240, 52, 95],
    [17, 17, 17],
];

/// A row of preset colours plus the full colour picker.
pub fn swatches(ui: &mut Ui, c: &mut Rgb) -> bool {
    let mut changed = ui.color_edit_button_srgb(c).changed();
    for pc in PRESETS.iter().rev() {
        let (r, resp) = ui.allocate_exact_size(egui::vec2(18.0, 18.0), Sense::click());
        let on = *c == *pc;
        let p = ui.painter();
        p.circle_filled(r.center(), 8.0, c32(*pc));
        p.circle_stroke(r.center(), 8.0, Stroke::new(if on { 2.0_f32 } else { 1.0_f32 }, if on { Color32::WHITE } else { LINE }));
        if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
            *c = *pc;
            changed = true;
        }
    }
    changed
}

/// A button in the client accent colour (primary) or the usual ghost/danger style.
pub fn abtn(ui: &mut Ui, label: &str, kind: Kind, size: egui::Vec2) -> Response {
    if kind == Kind::Primary {
        let b = egui::Button::new(bold(label, 14.0).color(Color32::WHITE))
            .fill(acc())
            .stroke(Stroke::new(1.0_f32, lerp(acc(), Color32::WHITE, 0.35)))
            .rounding(12.0)
            .min_size(size);
        ui.add(b).on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        btn(ui, label, kind, true, size)
    }
}

/* ------------------------------------------------------------------ */
/* Sidebar navigation (client mode)                                    */
/* ------------------------------------------------------------------ */

pub fn client_nav(ui: &mut Ui, icon_name: &str, label: &str, active: bool) -> bool {
    let w = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(w, 38.0), Sense::click());
    let p = ui.painter();
    if active {
        p.rect_filled(rect, 11.0, with_alpha(acc(), 0.16));
        p.rect_filled(
            egui::Rect::from_min_size(egui::pos2(rect.left() + 1.0, rect.top() + 9.0), egui::vec2(3.0, rect.height() - 18.0)),
            2.0,
            acc(),
        );
    } else if resp.hovered() {
        p.rect_filled(rect, 11.0, rgba(0xffffff, 0.05));
    }
    let col = if active || resp.hovered() { TEXT } else { MUTED };
    icon(p, icon_name, rect.left() + 12.0, rect.top() + 9.0, col);
    p.text(egui::pos2(rect.left() + 42.0, rect.center().y), egui::Align2::LEFT_CENTER, label, font_med(14.0), col);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}

/// 20px icons on a 24 grid, drawn with lines like the launcher's own.
pub fn icon(p: &egui::Painter, kind: &str, x: f32, y: f32, col: Color32) {
    let k = 20.0 / 24.0;
    let pt = |a: f32, b: f32| egui::pos2(x + a * k, y + b * k);
    let st = Stroke::new(1.7_f32, col);
    let line = |a: (f32, f32), b: (f32, f32)| p.line_segment([pt(a.0, a.1), pt(b.0, b.1)], st);
    let rect = |a: (f32, f32), b: (f32, f32)| egui::Rect::from_min_max(pt(a.0, a.1), pt(b.0, b.1));
    match kind {
        "hud" => {
            p.rect_stroke(rect((3., 5.), (21., 19.)), 3.0, st);
            line((6.5, 9.), (12., 9.));
            line((6.5, 12.), (9.5, 12.));
            p.rect_filled(rect((9., 15.), (15., 16.6)), 1.0, col);
        }
        "crosshair" => {
            p.circle_stroke(pt(12., 12.), 6.0 * k, st);
            line((12., 2.5), (12., 7.));
            line((12., 17.), (12., 21.5));
            line((2.5, 12.), (7., 12.));
            line((17., 12.), (21.5, 12.));
        }
        "palette" => {
            p.circle_stroke(pt(12., 12.), 9.0 * k, st);
            for (a, b) in [(8., 10.), (12., 7.), (16., 10.), (15.5, 15.)] {
                p.circle_filled(pt(a, b), 1.5 * k, col);
            }
        }
        "keys" => {
            p.rect_stroke(rect((2., 6.), (22., 18.)), 3.0, st);
            for a in [5.5, 9.5, 13.5, 17.5] {
                p.rect_filled(rect((a, 9.), (a + 1.8, 10.8)), 0.5, col);
            }
            p.rect_filled(rect((7., 13.), (17., 14.8)), 0.8, col);
        }
        "gauge" => {
            let n = 14;
            for i in 0..n {
                let a0 = std::f32::consts::PI * (1.0 + i as f32 / n as f32);
                let a1 = std::f32::consts::PI * (1.0 + (i + 1) as f32 / n as f32);
                line((12. + 9. * a0.cos(), 15. + 9. * a0.sin()), (12. + 9. * a1.cos(), 15. + 9. * a1.sin()));
            }
            line((12., 15.), (16.5, 9.5));
            line((3., 15.), (21., 15.));
        }
        "layers" => {
            let top = [(12., 3.), (21., 8.), (12., 13.), (3., 8.), (12., 3.)];
            for i in 0..4 {
                line(top[i], top[i + 1]);
            }
            line((3., 12.), (12., 17.));
            line((12., 17.), (21., 12.));
            line((3., 16.), (12., 21.));
            line((12., 21.), (21., 16.));
        }
        other => crate::gui::draw_icon(p, other, x, y, col),
    }
}
