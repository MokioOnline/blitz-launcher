//! Small drawing helpers shared by the texture pack screens.

use std::collections::{HashMap, HashSet};

use eframe::egui::{self, vec2, Color32, Margin, Painter, Pos2, Rect, Response, Rounding, Sense, Stroke, TextureHandle, Ui};

use super::doc::{Px, Tool};
use crate::gui::images::{color_image, decode_image};
use crate::gui::theme::*;
use crate::gui::widgets::{fit, uv_full};

pub fn px_color(c: Px) -> Color32 {
    Color32::from_rgba_unmultiplied(c[0], c[1], c[2], c[3])
}

pub fn color_px(c: Color32) -> Px {
    c.to_srgba_unmultiplied()
}

/// `block/oak_planks` -> `Oak planks`.
pub fn pretty(rel: &str) -> String {
    let name = rel.rsplit('/').next().unwrap_or(rel).replace('_', " ");
    let mut cs = name.chars();
    match cs.next() {
        Some(f) => f.to_uppercase().collect::<String>() + cs.as_str(),
        None => name,
    }
}

/// A rounded, bordered surface.
pub fn card(margin: impl Into<Margin>) -> egui::Frame {
    egui::Frame::none()
        .fill(PANEL())
        .rounding(Rounding::same(16.0))
        .stroke(Stroke::new(1.0_f32, LINE()))
        .inner_margin(margin)
}

/* ------------------------------------------------------------------ */
/* Thumbnails                                                           */
/* ------------------------------------------------------------------ */

/// Small pictures made from files on demand, a few per frame so scrolling stays smooth.
#[derive(Default)]
pub struct Thumbs {
    map: HashMap<String, TextureHandle>,
    missing: HashSet<String>,
}

impl Thumbs {
    pub fn get(
        &mut self,
        ctx: &egui::Context,
        key: &str,
        budget: &mut usize,
        load: impl FnOnce() -> Option<Vec<u8>>,
    ) -> Option<TextureHandle> {
        if let Some(t) = self.map.get(key) {
            return Some(t.clone());
        }
        if self.missing.contains(key) {
            return None;
        }
        if *budget == 0 {
            ctx.request_repaint();
            return None;
        }
        *budget -= 1;
        match load().and_then(|b| decode_image(&b, 0)) {
            Some(img) => {
                let t = ctx.load_texture(format!("pk:{}", key), color_image(&img), egui::TextureOptions::NEAREST);
                self.map.insert(key.to_string(), t.clone());
                Some(t)
            }
            None => {
                self.missing.insert(key.to_string());
                None
            }
        }
    }

    pub fn forget(&mut self, key: &str) {
        self.map.remove(key);
        self.missing.remove(key);
    }

    /// Drop every picture except pack icons.
    pub fn forget_textures(&mut self) {
        self.map.retain(|k, _| k.starts_with("icon:"));
        self.missing.retain(|k| k.starts_with("icon:"));
    }

    /// Drop only the pictures of vanilla textures.
    pub fn forget_vanilla(&mut self) {
        self.map.retain(|k, _| !k.starts_with("v:"));
        self.missing.retain(|k| !k.starts_with("v:"));
    }
}

/* ------------------------------------------------------------------ */
/* Pictures and animations                                              */
/* ------------------------------------------------------------------ */

/// A tall picture made of square frames is an animation: how many frames it holds.
pub fn frame_count(t: &TextureHandle) -> usize {
    let [w, h] = t.size();
    if w > 0 && h >= 2 * w && h % w == 0 {
        h / w
    } else {
        1
    }
}

/// Draw frame `f` of a (possibly stacked) texture so that it fits `side` pixels, centred in `rect`.
pub fn draw_frame(p: &Painter, t: &TextureHandle, rect: Rect, f: usize, side: f32) {
    let n = frame_count(t);
    let [tw, th] = t.size();
    let (fw, fh) = (tw as f32, th as f32 / n as f32);
    let m = fw.max(fh).max(1.0);
    let s = if side >= m { (side / m).floor() } else { side / m };
    let uv = Rect::from_min_max(egui::pos2(0.0, f as f32 / n as f32), egui::pos2(1.0, (f + 1) as f32 / n as f32));
    p.image(t.id(), Rect::from_center_size(rect.center(), vec2(fw * s, fh * s)), uv, Color32::WHITE);
}

/// Draw a whole single-frame picture, as large as fits in `rect` (whole-number scale when it can).
pub fn draw_fit(p: &Painter, t: &TextureHandle, rect: Rect) {
    draw_fit_tint(p, t, rect, Color32::WHITE);
}

/// Like `draw_fit`, drawn with a tint (white keeps the colours; less opaque white fades it).
pub fn draw_fit_tint(p: &Painter, t: &TextureHandle, rect: Rect, tint: Color32) {
    let [tw, th] = t.size();
    let (fw, fh) = (tw as f32, th as f32);
    let side = rect.width().min(rect.height());
    let m = fw.max(fh).max(1.0);
    let s = if side >= m { (side / m).floor() } else { side / m };
    p.image(t.id(), Rect::from_center_size(rect.center(), vec2(fw * s, fh * s)), uv_full(), tint);
}

/// Which frame of an animation to show right now (8 frames a second).
pub fn preview_frame(ui: &Ui, n: usize) -> usize {
    if n > 1 {
        ui.ctx().request_repaint();
        (ui.input(|i| i.time) * 8.0) as usize % n
    } else {
        0
    }
}

/// A see-through checkerboard behind pictures.
pub fn checker(p: &Painter, rect: Rect, size: f32) {
    let p = p.with_clip_rect(rect);
    let vis = p.clip_rect();
    if vis.width() <= 0.0 || vis.height() <= 0.0 {
        return;
    }
    p.rect_filled(vis, 0.0, PANEL2());
    let light = LINE();
    let x0 = ((vis.left() - rect.left()) / size).floor().max(0.0) as i32;
    let x1 = ((vis.right() - rect.left()) / size).ceil() as i32;
    let y0 = ((vis.top() - rect.top()) / size).floor().max(0.0) as i32;
    let y1 = ((vis.bottom() - rect.top()) / size).ceil() as i32;
    for y in y0..y1 {
        for x in x0..x1 {
            if (x + y) % 2 == 0 {
                let r = Rect::from_min_size(egui::pos2(rect.left() + x as f32 * size, rect.top() + y as f32 * size), vec2(size, size));
                p.rect_filled(r, 0.0, light);
            }
        }
    }
}

/// A pack's icon, or its first letter on a violet tile.
pub fn pack_icon(p: &Painter, rect: Rect, tex: Option<&TextureHandle>, name: &str) {
    match tex {
        Some(t) => {
            p.image(t.id(), rect, uv_full(), Color32::WHITE);
            p.rect_stroke(rect, 0.0, Stroke::new(1.0_f32, LINE()));
        }
        None => {
            p.rect_filled(rect, (rect.width() * 0.16).min(14.0), lerp(PANEL2(), VIOLET(), 0.25));
            let ch = name.chars().next().unwrap_or('P').to_uppercase().to_string();
            p.text(rect.center(), egui::Align2::CENTER_CENTER, ch, font_bold(rect.width() * 0.42), ACCENT());
        }
    }
}

/* ------------------------------------------------------------------ */
/* Controls                                                             */
/* ------------------------------------------------------------------ */

/// A row of equal choices in one rounded bar; returns the one clicked.
pub fn segmented(ui: &mut Ui, salt: &str, labels: &[&str], sel: usize) -> Option<usize> {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 38.0), Sense::hover());
    ui.painter().rect_filled(rect, 11.0, FIELD_BG());
    ui.painter().rect_stroke(rect, 11.0, Stroke::new(1.0_f32, LINE()));
    let cw = rect.width() / labels.len().max(1) as f32;
    let mut clicked = None;
    for (i, l) in labels.iter().enumerate() {
        let r = Rect::from_min_size(rect.min + vec2(cw * i as f32, 0.0), vec2(cw, rect.height())).shrink(3.0);
        let resp = ui.interact(r, ui.id().with((salt, i)), Sense::click());
        if i == sel {
            ui.painter().rect_filled(r, 8.0, VIOLET());
        } else if resp.hovered() {
            ui.painter().rect_filled(r, 8.0, overlay(0.06));
        }
        let label = fit(ui, l, font_med(13.5), r.width() - 8.0);
        ui.painter()
            .text(r.center(), egui::Align2::CENTER_CENTER, label, font_med(13.5), if i == sel { ON_PRIMARY() } else { MUTED() });
        if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
            clicked = Some(i);
        }
    }
    clicked
}

/// A small pill used for filters.
pub fn chip(ui: &mut Ui, text: &str, on: bool) -> Response {
    let b = egui::Button::new(med(text, 13.0).color(if on { ON_PRIMARY() } else { MUTED() }))
        .fill(if on { VIOLET() } else { overlay(0.05) })
        .stroke(Stroke::new(1.0_f32, if on { primary_edge() } else { LINE() }))
        .rounding(Rounding::same(14.0));
    ui.add(b).on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// A square tool button with a drawn icon. `key` is the keyboard shortcut shown in the tooltip.
pub fn tool_button(ui: &mut Ui, tool: Tool, on: bool, label: &str, key: &str) -> Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(46.0, 46.0), Sense::click());
    let p = ui.painter();
    let fill = if on {
        VIOLET()
    } else if resp.hovered() {
        overlay(0.09)
    } else {
        overlay(0.04)
    };
    p.rect_filled(rect, 12.0, fill);
    p.rect_stroke(rect, 12.0, Stroke::new(1.0_f32, if on { primary_edge() } else { LINE() }));
    tool_icon(p, tool, rect.center(), if on { ON_PRIMARY() } else { TEXT() });
    resp.on_hover_text(format!("{}  ({})", label, key)).on_hover_cursor(egui::CursorIcon::PointingHand)
}

fn poly(p: &Painter, pts: &[Pos2], st: Stroke) {
    for i in 0..pts.len() {
        p.line_segment([pts[i], pts[(i + 1) % pts.len()]], st);
    }
}

/// Little line drawings of the tools, on a 24 x 24 grid centred on `c`.
fn tool_icon(p: &Painter, tool: Tool, c: Pos2, col: Color32) {
    let pt = |x: f32, y: f32| c + vec2(x - 12.0, y - 12.0);
    let st = Stroke::new(1.8_f32, col);
    match tool {
        Tool::Pencil => {
            p.line_segment([pt(7.0, 17.0), pt(17.0, 7.0)], Stroke::new(4.0_f32, col));
            p.rect_filled(Rect::from_center_size(pt(5.5, 18.5), vec2(3.5, 3.5)), 1.0, col);
            p.line_segment([pt(17.5, 5.5), pt(19.5, 7.5)], Stroke::new(2.6_f32, col));
        }
        Tool::Eraser => {
            poly(p, &[pt(4.0, 15.0), pt(12.0, 6.0), pt(20.0, 13.0), pt(12.0, 22.0)], st);
            p.line_segment([pt(8.0, 10.5), pt(16.0, 17.5)], st);
        }
        Tool::Fill => {
            poly(p, &[pt(4.0, 12.0), pt(11.0, 5.0), pt(18.0, 12.0), pt(11.0, 19.0)], st);
            p.line_segment([pt(11.0, 5.0), pt(11.0, 2.5)], st);
            p.circle_filled(pt(19.5, 17.5), 2.4, col);
        }
        Tool::Picker => {
            p.line_segment([pt(5.0, 19.0), pt(14.0, 10.0)], Stroke::new(2.6_f32, col));
            p.circle_stroke(pt(16.5, 7.5), 3.6, st);
            p.circle_filled(pt(4.5, 19.5), 1.6, col);
        }
        Tool::Line => {
            p.line_segment([pt(5.0, 19.0), pt(19.0, 5.0)], st);
            p.circle_filled(pt(5.0, 19.0), 2.4, col);
            p.circle_filled(pt(19.0, 5.0), 2.4, col);
        }
        Tool::Rect => {
            p.rect_stroke(Rect::from_min_max(pt(4.5, 7.0), pt(19.5, 17.0)), 2.0, st);
        }
        Tool::Select => {
            // a box drawn as four corners
            for (a, b, e) in [
                ((4.0, 9.0), (4.0, 4.0), (9.0, 4.0)),
                ((15.0, 4.0), (20.0, 4.0), (20.0, 9.0)),
                ((20.0, 15.0), (20.0, 20.0), (15.0, 20.0)),
                ((9.0, 20.0), (4.0, 20.0), (4.0, 15.0)),
            ] {
                p.line_segment([pt(a.0, a.1), pt(b.0, b.1)], st);
                p.line_segment([pt(b.0, b.1), pt(e.0, e.1)], st);
            }
            p.circle_filled(pt(12.0, 12.0), 2.2, col);
        }
        Tool::Hand => {
            p.line_segment([pt(12.0, 3.5), pt(12.0, 20.5)], st);
            p.line_segment([pt(3.5, 12.0), pt(20.5, 12.0)], st);
            poly(p, &[pt(12.0, 2.5), pt(9.5, 5.5), pt(14.5, 5.5)], st);
            poly(p, &[pt(12.0, 21.5), pt(9.5, 18.5), pt(14.5, 18.5)], st);
            poly(p, &[pt(2.5, 12.0), pt(5.5, 9.5), pt(5.5, 14.5)], st);
            poly(p, &[pt(21.5, 12.0), pt(18.5, 9.5), pt(18.5, 14.5)], st);
        }
    }
}
