//! Painting for the previews: the fake game scene, HUD modules and the crosshair.

use std::sync::Arc;

use eframe::egui::{self, epaint::Galley, Color32, FontId, Id, Painter, Pos2, Rect, Sense, Stroke, Ui, Vec2};

use super::data::*;
use super::ui::*;
use crate::gui::theme::*;

/* ------------------------------------------------------------------ */
/* HUD items                                                           */
/* ------------------------------------------------------------------ */

pub enum Kind {
    Text(Vec<Arc<Galley>>),
    Keys { ks: f32, gap: f32, layout: usize, font: FontId, text: Color32 },
}

pub struct Item {
    pub size: Vec2,
    pub kind: Kind,
    pub bg: Option<Color32>,
    pub border: Option<(Color32, f32)>,
    pub shadow: bool,
    pub round: f32,
    pub pad: f32,
    pub line_gap: f32,
}

fn sample_lines(id: &str, mc: &ModuleCfg) -> Vec<String> {
    let o = |k: &str| mc.opt(id, k);
    let b = |k: &str| mc.optb(id, k);
    let i = |k: &str| mc.opti(id, k);
    match id {
        "fps" => {
            let mut v = vec![["144 FPS", "FPS: 144", "[144]"][i("format").min(2)].to_string()];
            if b("avg") {
                v.push("Avg 138".into());
            }
            v
        }
        "cps" => {
            let both = i("buttons") == 1;
            let n = if both { "7 | 4" } else { "7" };
            vec![if b("label") { format!("{} CPS", n) } else { n.to_string() }]
        }
        "ping" => vec![if i("style") == 0 { "42 ms".into() } else { "Ping: 42".to_string() }],
        "coords" => {
            let d = o("dec").round().max(0.0) as usize;
            let mut v = vec![if b("y") {
                format!("XYZ: {:.d$} / {:.d$} / {:.d$}", 128.3456, 64.0, -302.6789, d = d)
            } else {
                format!("XZ: {:.d$} / {:.d$}", 128.3456, -302.6789, d = d)
            }];
            if b("biome") {
                v.push("Biome: Plains".into());
            }
            v
        }
        "direction" => vec![if i("style") == 0 { "N".into() } else { "Facing: North (-Z)".to_string() }],
        "clock" => {
            let s = b("sec");
            vec![match (i("fmt"), s) {
                (0, false) => "14:32".to_string(),
                (0, true) => "14:32:07".to_string(),
                (_, false) => "2:32 PM".to_string(),
                (_, true) => "2:32:07 PM".to_string(),
            }]
        }
        "memory" => {
            let (used, total) = if i("unit") == 0 { ("2150", "4096 MB") } else { ("2.1", "4.0 GB") };
            vec![if b("pct") { format!("Mem: {} / {} (52%)", used, total) } else { format!("Mem: {} / {}", used, total) }]
        }
        "speed" => vec![if i("unit") == 0 { "4.3 b/s".into() } else { "15.5 km/h".to_string() }],
        "day" => vec!["Day 12".into()],
        "server" => vec!["play.example.net".into()],
        "combo" => vec!["Combo: 3".into()],
        "reach" => {
            let d = o("dec").round().max(0.0) as usize;
            vec![format!("{:.d$} blocks", 2.97, d = d)]
        }
        "armor" => {
            let parts = [("Helm", 363, 100), ("Chest", 502, 92), ("Legs", 412, 88), ("Boots", 355, 97)];
            let f = |(n, v, p): (&str, i32, i32)| match i("mode") {
                0 => format!("{} {}", n, v),
                1 => format!("{} {}%", n, p),
                _ => format!("{} {}", n, "|".repeat((p / 10).max(1) as usize)),
            };
            if i("layout") == 0 {
                parts.iter().map(|x| f(*x)).collect()
            } else {
                vec![parts.iter().map(|x| f(*x)).collect::<Vec<_>>().join("   ")]
            }
        }
        "potions" => {
            if b("timer") {
                vec!["Speed II  1:24".into(), "Strength  0:45".into()]
            } else {
                vec!["Speed II".into(), "Strength".into()]
            }
        }
        "sprint" => vec![if b("status") { "[Sprinting (Toggled)]".into() } else { "Sprint".to_string() }],
        "scoreboard" => vec!["Bedwars".into(), "Red: Alive".into(), "Blue: Alive".into(), "Green: 2 left".into()],
        _ => vec![def(id).map(|d| d.name).unwrap_or("?").to_string()],
    }
}

/// Work out how big a module is and what it looks like with the current settings.
pub fn measure(ui: &Ui, id: &str, mc: &ModuleCfg, ap: &Appearance, unit: f32) -> Item {
    let s = unit * mc.scale * ap.hud_scale;
    let fs = (13.0 * s).max(5.0);
    let font = match ap.font {
        0 => font_reg(fs),
        1 => font_med(fs),
        _ => font_bold(fs),
    };
    let alpha = (mc.opacity * ap.hud_opacity).clamp(0.0, 1.0);
    let base = if mc.custom_color {
        c32(mc.color)
    } else if ap.chroma {
        ui.ctx().request_repaint();
        chroma(ui.input(|i| i.time), ap.chroma_speed)
    } else {
        c32(ap.text_color)
    };
    let col = base.gamma_multiply(alpha);
    let bg_on = match mc.bg {
        0 => ap.bg,
        1 => true,
        _ => false,
    };
    let bg = if bg_on {
        Some(Color32::from_rgba_unmultiplied(ap.bg_color[0], ap.bg_color[1], ap.bg_color[2], (ap.bg_opacity * alpha * 255.0) as u8))
    } else {
        None
    };
    let border = if ap.border { Some((c32(ap.border_color).gamma_multiply(alpha), (ap.border_width * s).max(0.5))) } else { None };
    let shadow = match mc.shadow {
        0 => ap.text_shadow,
        1 => true,
        _ => false,
    };
    let pad = (ap.padding * s).max(0.0);
    let round = (ap.corner * s).max(0.0);
    let line_gap = 2.0 * s;

    if id == "keystrokes" {
        let ks = mc.opt(id, "size") * s * 0.9;
        let gap = 3.0 * s;
        let layout = mc.opti(id, "layout");
        let mut h = ks * 2.0 + gap;
        if layout >= 1 {
            h += ks * 0.6 + gap;
        }
        if layout == 2 {
            h += ks * 0.8 + gap;
        }
        let w = ks * 3.0 + gap * 2.0;
        return Item {
            size: egui::vec2(w, h),
            kind: Kind::Keys { ks, gap, layout, font, text: col },
            bg,
            border,
            shadow,
            round: round.min(ks * 0.4),
            pad: 0.0,
            line_gap,
        };
    }

    let lines = sample_lines(id, mc);
    let galleys: Vec<Arc<Galley>> = lines.into_iter().map(|l| ui.fonts(|f| f.layout_no_wrap(l, font.clone(), col))).collect();
    let w = galleys.iter().map(|g| g.size().x).fold(0.0_f32, f32::max);
    let h: f32 = galleys.iter().map(|g| g.size().y).sum::<f32>() + galleys.len().saturating_sub(1) as f32 * line_gap;
    Item { size: egui::vec2(w + pad * 2.0, h + pad * 2.0), kind: Kind::Text(galleys), bg, border, shadow, round, pad, line_gap }
}

pub fn draw_item(p: &Painter, it: &Item, pos: Pos2) {
    let r = Rect::from_min_size(pos, it.size);
    match &it.kind {
        Kind::Text(gs) => {
            if let Some(bg) = it.bg {
                p.rect_filled(r, it.round, bg);
            }
            if let Some((c, w)) = it.border {
                p.rect_stroke(r, it.round, Stroke::new(w, c));
            }
            let mut y = pos.y + it.pad;
            for g in gs {
                let gp = egui::pos2(pos.x + it.pad, y);
                if it.shadow {
                    p.galley_with_override_text_color(gp + egui::vec2(1.0, 1.0), g.clone(), Color32::from_black_alpha(150));
                }
                p.galley(gp, g.clone(), Color32::WHITE);
                y += g.size().y + it.line_gap;
            }
        }
        Kind::Keys { ks, gap, layout, font, text } => {
            let key_bg = it.bg.unwrap_or_else(|| Color32::from_black_alpha(90));
            let key = |p: &Painter, rc: Rect, label: &str, pressed: bool| {
                let fill = if pressed { with_alpha(acc(), 0.85) } else { key_bg };
                p.rect_filled(rc, it.round, fill);
                if let Some((c, w)) = it.border {
                    p.rect_stroke(rc, it.round, Stroke::new(w, c));
                }
                p.text(rc.center(), egui::Align2::CENTER_CENTER, label, font.clone(), *text);
            };
            let ks = *ks;
            let g = *gap;
            let col = |i: f32| pos.x + i * (ks + g);
            key(p, Rect::from_min_size(egui::pos2(col(1.0), pos.y), egui::vec2(ks, ks)), "W", true);
            let y1 = pos.y + ks + g;
            for (i, l) in ["A", "S", "D"].iter().enumerate() {
                key(p, Rect::from_min_size(egui::pos2(col(i as f32), y1), egui::vec2(ks, ks)), l, false);
            }
            let mut y = y1 + ks + g;
            if *layout >= 1 {
                key(p, Rect::from_min_size(egui::pos2(pos.x, y), egui::vec2(ks * 3.0 + g * 2.0, ks * 0.6)), "---", false);
                y += ks * 0.6 + g;
            }
            if *layout == 2 {
                let w2 = (ks * 3.0 + g * 2.0 - g) / 2.0;
                key(p, Rect::from_min_size(egui::pos2(pos.x, y), egui::vec2(w2, ks * 0.8)), "LMB", false);
                key(p, Rect::from_min_size(egui::pos2(pos.x + w2 + g, y), egui::vec2(w2, ks * 0.8)), "RMB", false);
            }
        }
    }
}

/* ------------------------------------------------------------------ */
/* Crosshair                                                           */
/* ------------------------------------------------------------------ */

/// `k` is the pixel scale, `spread` 0..1 how far a dynamic crosshair is open, `hit` flashes it.
pub fn paint_crosshair(p: &Painter, c: Pos2, ch: &Crosshair, k: f32, spread: f32, hit: bool) {
    if !ch.enabled {
        return;
    }
    let base = if hit && ch.hit_flash { c32(ch.hit_color) } else { c32(ch.color) };
    let col = base.gamma_multiply(ch.opacity);
    let ocol = c32(ch.outline_color).gamma_multiply(ch.opacity);
    let ow = ch.outline_width * k;
    let gap = (ch.gap + if ch.dynamic { ch.dynamic_amount * spread } else { 0.0 }) * k;
    let s = ch.size * k;
    let th = (ch.thickness * k).max(1.0);
    let dot = |p: &Painter| {
        let r = (ch.dot_size * k / 2.0).max(0.8);
        if ch.outline {
            p.circle_filled(c, r + ow, ocol);
        }
        p.circle_filled(c, r, col);
    };
    match ch.style {
        0 => {
            let mut arms = vec![
                Rect::from_min_max(egui::pos2(c.x + gap, c.y - th / 2.0), egui::pos2(c.x + gap + s, c.y + th / 2.0)),
                Rect::from_min_max(egui::pos2(c.x - gap - s, c.y - th / 2.0), egui::pos2(c.x - gap, c.y + th / 2.0)),
                Rect::from_min_max(egui::pos2(c.x - th / 2.0, c.y + gap), egui::pos2(c.x + th / 2.0, c.y + gap + s)),
            ];
            if !ch.t_shape {
                arms.push(Rect::from_min_max(egui::pos2(c.x - th / 2.0, c.y - gap - s), egui::pos2(c.x + th / 2.0, c.y - gap)));
            }
            if ch.outline {
                for a in &arms {
                    p.rect_filled(a.expand(ow), 0.0, ocol);
                }
            }
            for a in &arms {
                p.rect_filled(*a, 0.0, col);
            }
            if ch.center_dot {
                dot(p);
            }
        }
        1 => dot(p),
        2 => {
            let r = s / 2.0 + gap;
            if ch.outline {
                p.circle_stroke(c, r, Stroke::new(th + ow * 2.0, ocol));
            }
            p.circle_stroke(c, r, Stroke::new(th, col));
            if ch.center_dot {
                dot(p);
            }
        }
        3 => {
            let r = s / 2.0 + gap;
            let rc = Rect::from_center_size(c, egui::vec2(r * 2.0, r * 2.0));
            if ch.outline {
                p.rect_stroke(rc, 0.0, Stroke::new(th + ow * 2.0, ocol));
            }
            p.rect_stroke(rc, 0.0, Stroke::new(th, col));
            if ch.center_dot {
                dot(p);
            }
        }
        _ => {
            let r = s / 2.0 + gap;
            let pts = vec![egui::pos2(c.x, c.y - r), egui::pos2(c.x + r, c.y), egui::pos2(c.x, c.y + r), egui::pos2(c.x - r, c.y)];
            if ch.outline {
                p.add(egui::Shape::closed_line(pts.clone(), Stroke::new(th + ow * 2.0, ocol)));
            }
            p.add(egui::Shape::closed_line(pts, Stroke::new(th, col)));
            if ch.center_dot {
                dot(p);
            }
        }
    }
}

/* ------------------------------------------------------------------ */
/* Scene                                                               */
/* ------------------------------------------------------------------ */

fn vgradient(p: &Painter, r: Rect, top: Color32, bottom: Color32) {
    let mut m = egui::Mesh::default();
    m.colored_vertex(r.left_top(), top);
    m.colored_vertex(r.right_top(), top);
    m.colored_vertex(r.right_bottom(), bottom);
    m.colored_vertex(r.left_bottom(), bottom);
    m.add_triangle(0, 1, 2);
    m.add_triangle(0, 2, 3);
    p.add(egui::Shape::mesh(m));
}

/// A little blocky world with a hotbar, so modules have something to sit on.
pub fn paint_scene(p: &Painter, r: Rect) {
    let horizon = r.top() + r.height() * 0.6;
    vgradient(p, Rect::from_min_max(r.min, egui::pos2(r.right(), horizon)), rgb(0x4d8fe0), rgb(0xa9d3f7));
    // sun and clouds
    let u = r.width() / 640.0;
    p.rect_filled(Rect::from_min_size(egui::pos2(r.right() - 120.0 * u, r.top() + 36.0 * u), egui::vec2(34.0 * u, 34.0 * u)), 2.0, rgb(0xfff2a8));
    for (cx, cy, w) in [(0.22, 0.14, 90.0), (0.55, 0.22, 120.0), (0.78, 0.1, 70.0)] {
        p.rect_filled(
            Rect::from_min_size(egui::pos2(r.left() + r.width() * cx, r.top() + r.height() * cy), egui::vec2(w * u, 14.0 * u)),
            6.0,
            Color32::from_white_alpha(170),
        );
    }
    // ground made of 20px blocks with a little variation
    let cell = 20.0 * u;
    let mut y = horizon;
    let mut row = 0;
    while y < r.bottom() {
        let mut x = r.left();
        let mut col = 0;
        while x < r.right() {
            let v = ((row * 7 + col * 13) % 5) as f32 / 5.0;
            let base = if row == 0 { lerp(rgb(0x4a9a3a), rgb(0x5cb046), v) } else { lerp(rgb(0x6b4a2e), rgb(0x7a5636), v) };
            let rc = Rect::from_min_max(egui::pos2(x, y), egui::pos2((x + cell).min(r.right()), (y + cell).min(r.bottom())));
            p.rect_filled(rc, 0.0, base);
            p.rect_stroke(rc, 0.0, Stroke::new(0.5_f32, Color32::from_black_alpha(40)));
            x += cell;
            col += 1;
        }
        y += cell;
        row += 1;
    }
    // hotbar
    let slot = 22.0 * u;
    let total = slot * 9.0;
    let top = r.bottom() - slot - 8.0 * u;
    for i in 0..9 {
        let rc = Rect::from_min_size(egui::pos2(r.center().x - total / 2.0 + slot * i as f32, top), egui::vec2(slot, slot));
        p.rect_filled(rc, 0.0, Color32::from_black_alpha(130));
        p.rect_stroke(rc, 0.0, Stroke::new(1.0_f32, if i == 2 { Color32::WHITE } else { Color32::from_white_alpha(60) }));
    }
}

/// The HUD editor canvas. Modules can be dragged when `interactive`. Returns the canvas rect.
pub fn hud_preview(ui: &mut Ui, w: f32, cfg: &mut Config, sel: &mut Option<String>, interactive: bool) -> Rect {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(w, w * 9.0 / 16.0), Sense::hover());
    let p = ui.painter_at(rect);
    paint_scene(&p, rect);
    let unit = rect.width() / 640.0;
    let Config { appearance, crosshair, modules, .. } = cfg;
    paint_crosshair(&p, rect.center(), crosshair, rect.width() / 427.0, 0.0, false);
    p.rect_stroke(rect, 0.0, Stroke::new(1.0_f32, LINE));

    let mut dragging = false;
    let (mut guide_x, mut guide_y) = (false, false);
    for d in MODULES.iter().filter(|d| d.hud) {
        let Some(mc) = modules.get(d.id) else { continue };
        if !mc.enabled {
            continue;
        }
        let item = measure(ui, d.id, mc, appearance, unit);
        let (mx, my) = (mc.x, mc.y);
        let mut pos = egui::pos2(rect.left() + mx * rect.width(), rect.top() + my * rect.height());
        pos.x = pos.x.min(rect.right() - item.size.x).max(rect.left());
        pos.y = pos.y.min(rect.bottom() - item.size.y).max(rect.top());
        let r = Rect::from_min_size(pos, item.size);
        let id = Id::new(("hud-item", d.id));
        let resp = ui.interact(r, id, if interactive { Sense::click_and_drag() } else { Sense::hover() });

        if interactive {
            if resp.clicked() || resp.drag_started() {
                *sel = Some(d.id.to_string());
            }
            if resp.drag_started() {
                if let Some(pp) = resp.interact_pointer_pos() {
                    ui.data_mut(|data| data.insert_temp(id, pp - pos));
                }
            }
            if resp.dragged() {
                dragging = true;
                ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
                let off: Vec2 = ui.data(|data| data.get_temp(id)).unwrap_or(Vec2::ZERO);
                if let Some(pp) = resp.interact_pointer_pos() {
                    let mut np = pp - off;
                    if appearance.snap_grid {
                        let g = (appearance.grid_size * unit).max(2.0);
                        np.x = rect.left() + ((np.x - rect.left()) / g).round() * g;
                        np.y = rect.top() + ((np.y - rect.top()) / g).round() * g;
                    }
                    if appearance.show_guides {
                        let snap = 6.0 * unit;
                        if (np.x + item.size.x / 2.0 - rect.center().x).abs() < snap {
                            np.x = rect.center().x - item.size.x / 2.0;
                            guide_x = true;
                        }
                        if (np.y + item.size.y / 2.0 - rect.center().y).abs() < snap {
                            np.y = rect.center().y - item.size.y / 2.0;
                            guide_y = true;
                        }
                    }
                    np.x = np.x.clamp(rect.left(), (rect.right() - item.size.x).max(rect.left()));
                    np.y = np.y.clamp(rect.top(), (rect.bottom() - item.size.y).max(rect.top()));
                    if let Some(m) = modules.get_mut(d.id) {
                        m.x = (np.x - rect.left()) / rect.width();
                        m.y = (np.y - rect.top()) / rect.height();
                    }
                    pos = np;
                }
            } else if resp.hovered() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
            }
        }
        draw_item(&p, &item, pos);

        let r = Rect::from_min_size(pos, item.size);
        let selected = sel.as_deref() == Some(d.id);
        if selected && interactive {
            p.rect_stroke(r.expand(2.0), 3.0, Stroke::new(1.6_f32, acc()));
            for c in [r.left_top(), r.right_top(), r.left_bottom(), r.right_bottom()] {
                p.rect_filled(Rect::from_center_size(c, egui::vec2(5.0, 5.0)), 1.0, acc());
            }
        } else if resp.hovered() && interactive {
            p.rect_stroke(r.expand(2.0), 3.0, Stroke::new(1.0_f32, Color32::from_white_alpha(110)));
        }
    }

    if dragging && appearance.snap_grid {
        let g = (appearance.grid_size * unit).max(2.0);
        let mut x = rect.left() + g;
        while x < rect.right() {
            p.line_segment([egui::pos2(x, rect.top()), egui::pos2(x, rect.bottom())], Stroke::new(0.5_f32, Color32::from_white_alpha(22)));
            x += g;
        }
        let mut y = rect.top() + g;
        while y < rect.bottom() {
            p.line_segment([egui::pos2(rect.left(), y), egui::pos2(rect.right(), y)], Stroke::new(0.5_f32, Color32::from_white_alpha(22)));
            y += g;
        }
    }
    let gs = Stroke::new(1.0_f32, with_alpha(acc(), 0.9));
    if guide_x {
        p.add(egui::Shape::dashed_line(&[egui::pos2(rect.center().x, rect.top()), egui::pos2(rect.center().x, rect.bottom())], gs, 5.0, 4.0));
    }
    if guide_y {
        p.add(egui::Shape::dashed_line(&[egui::pos2(rect.left(), rect.center().y), egui::pos2(rect.right(), rect.center().y)], gs, 5.0, 4.0));
    }
    rect
}

/// A small strip showing three modules with the current look (for the Appearance page).
pub fn mini_hud(ui: &mut Ui, w: f32, cfg: &Config) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(w, 150.0), Sense::hover());
    let p = ui.painter_at(rect);
    vgradient(&p, rect, rgb(0x3a5f8f), rgb(0x1d2f4a));
    p.rect_stroke(rect, 10.0, Stroke::new(1.0_f32, LINE));
    let unit = 1.25;
    let mut y = rect.top() + 12.0;
    for id in ["fps", "cps", "coords"] {
        let Some(d) = def(id) else { continue };
        let mc = cfg.modules.get(id).cloned().unwrap_or_else(|| ModuleCfg::for_def(d));
        let it = measure(ui, id, &mc, &cfg.appearance, unit);
        draw_item(&p, &it, egui::pos2(rect.left() + 14.0, y));
        y += it.size.y + 8.0;
    }
    let mut ks = cfg.modules.get("keystrokes").cloned().unwrap_or_else(|| ModuleCfg::for_def(def("keystrokes").unwrap()));
    ks.opts.insert("layout".into(), 0.0);
    let it = measure(ui, "keystrokes", &ks, &cfg.appearance, unit * 0.9);
    draw_item(&p, &it, egui::pos2(rect.right() - it.size.x - 18.0, rect.top() + 12.0));
    paint_crosshair(&p, egui::pos2(rect.center().x, rect.center().y + 6.0), &cfg.crosshair, 2.0, 0.0, false);
}
