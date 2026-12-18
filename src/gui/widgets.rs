//! Small reusable widgets in the Blitz style.

use eframe::egui::{self, Align, Color32, CursorIcon, Layout, Margin, Response, Rounding, Sense, Stroke, Ui, Vec2};

use super::theme::*;

#[derive(Clone, Copy, PartialEq)]
pub enum Kind {
    Primary,
    Ghost,
    Danger,
    Stop,
}

fn button(ui: &mut Ui, label: &str, kind: Kind, enabled: bool, size: Vec2, small: bool) -> Response {
    let (fill, stroke, txt) = match kind {
        Kind::Primary => (VIOLET(), Stroke::new(1.0_f32, primary_edge()), ON_PRIMARY()),
        Kind::Ghost => (overlay(0.05), Stroke::new(1.0_f32, LINE()), TEXT()),
        Kind::Danger => (Color32::TRANSPARENT, Stroke::new(1.0_f32, DANGER()), DANGER()),
        Kind::Stop => (DANGER(), Stroke::new(1.0_f32, DANGER()), ON_PRIMARY()),
    };
    let (text, rounding) = if small { (med(label, 13.0), 10.0) } else { (bold(label, 14.0), 12.0) };
    let b = egui::Button::new(text.color(txt)).fill(fill).stroke(stroke).rounding(rounding).min_size(size);
    let r = ui.add_enabled(enabled, b);
    if enabled {
        r.on_hover_cursor(CursorIcon::PointingHand)
    } else {
        r
    }
}

/// The standard launcher button.
pub fn btn(ui: &mut Ui, label: &str, kind: Kind, enabled: bool, size: Vec2) -> Response {
    button(ui, label, kind, enabled, size, false)
}

/// A smaller, lighter button for dense rows (instance cards).
pub fn btn_small(ui: &mut Ui, label: &str, kind: Kind, enabled: bool, size: Vec2) -> Response {
    button(ui, label, kind, enabled, size, true)
}

/// A row of fixed-width buttons centred in the available width.
/// Each item is `(label, kind, enabled, width)`; returns the index of the one clicked.
pub fn button_row(ui: &mut Ui, height: f32, items: &[(&str, Kind, bool, f32)]) -> Option<usize> {
    let gap = 10.0;
    let total: f32 = items.iter().map(|b| b.3).sum::<f32>() + gap * items.len().saturating_sub(1) as f32;
    let pad = ((ui.available_width() - total) / 2.0).max(0.0);
    let mut clicked = None;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = gap;
        ui.add_space((pad - gap).max(0.0));
        for (i, (label, kind, enabled, w)) in items.iter().enumerate() {
            if btn(ui, label, *kind, *enabled, egui::vec2(*w, height)).clicked() {
                clicked = Some(i);
            }
        }
    });
    clicked
}

/// The whole texture, for painting images.
pub fn uv_full() -> egui::Rect {
    egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0))
}

/// Centre a column of at most `max_w` pixels in the available width.
/// `add` receives the column's width.
pub fn centered<R>(ui: &mut Ui, max_w: f32, add: impl FnOnce(&mut Ui, f32) -> R) -> R {
    let avail = ui.available_width();
    let w = avail.min(max_w);
    let pad = ((avail - w) / 2.0).max(0.0);
    let spacing = ui.spacing().item_spacing;
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        ui.add_space(pad);
        ui.allocate_ui_with_layout(egui::vec2(w, 0.0), Layout::top_down(Align::Min), |ui| {
            ui.spacing_mut().item_spacing = spacing;
            ui.set_width(w);
            add(ui, w)
        })
        .inner
    })
    .inner
}

/// A thin red -> violet -> blue line in the Blitz logo colours, centred in the current layout.
pub fn accent_rule(ui: &mut Ui, w: f32) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(w, 3.0), Sense::hover());
    let n = 48;
    let sw = rect.width() / n as f32;
    for i in 0..n {
        let t = (i as f32 + 0.5) / n as f32;
        let col = if t < 0.5 { lerp(RED(), VIOLET(), t * 2.0) } else { lerp(VIOLET(), BLUE(), (t - 0.5) * 2.0) };
        let r = egui::Rect::from_min_size(egui::pos2(rect.left() + sw * i as f32, rect.top()), egui::vec2(sw + 0.6, 3.0));
        ui.painter().rect_filled(r, 0.0, col);
    }
}

/// Centred page title with a short accent line and an optional one-line subtitle.
pub fn page_header(ui: &mut Ui, title: &str, subtitle: &str) {
    ui.vertical_centered(|ui| {
        ui.add_space(4.0);
        ui.label(bold(title, 32.0));
        ui.add_space(2.0);
        accent_rule(ui, 64.0);
        if !subtitle.is_empty() {
            ui.add_space(2.0);
            ui.label(reg(subtitle, 14.0).color(MUTED()));
        }
    });
    ui.add_space(14.0);
}

/// How many `cell`-wide columns (separated by `gap`) fit in `w`, and the width they take together.
pub fn grid_width(w: f32, cell: f32, gap: f32) -> (usize, f32) {
    let cols = (((w + gap) / (cell + gap)) as usize).max(1);
    (cols, cols as f32 * (cell + gap) - gap)
}

pub fn card_frame() -> egui::Frame {
    egui::Frame::none()
        .fill(PANEL())
        .rounding(Rounding::same(18.0))
        .stroke(Stroke::new(1.0_f32, LINE()))
        .inner_margin(Margin::same(20.0))
}

/// A bordered panel of the given outer width.
pub fn panel<R>(ui: &mut Ui, width: f32, danger: bool, add: impl FnOnce(&mut Ui) -> R) -> R {
    let mut f = card_frame();
    if danger {
        f = f.stroke(Stroke::new(1.0_f32, DANGER()));
    }
    f.show(ui, |ui| {
        ui.set_width((width - 42.0).max(100.0));
        add(ui)
    })
    .inner
}

pub fn panel_title(ui: &mut Ui, title: &str, danger: bool) {
    ui.label(bold(title, 16.0).color(if danger { DANGER() } else { TEXT() }));
}

pub fn hint(ui: &mut Ui, text: &str) {
    ui.label(reg(text, 12.5).color(MUTED()));
}

pub fn label(ui: &mut Ui, text: &str) {
    ui.label(med(text, 14.0));
}

pub fn tag(ui: &mut Ui, text: &str, bg: Color32, fg: Color32) {
    egui::Frame::none()
        .fill(bg)
        .rounding(Rounding::same(8.0))
        .inner_margin(Margin::symmetric(8.0, 3.0))
        .show(ui, |ui| {
            ui.label(reg(text, 12.0).color(fg));
        });
}

pub fn field(ui: &mut Ui, text: &mut String, hint_text: &str, width: f32) -> Response {
    ui.add(
        egui::TextEdit::singleline(text)
            .hint_text(reg(hint_text, 14.0).color(MUTED()))
            .desired_width(width)
            .margin(egui::vec2(12.0, 11.0))
            .font(font_reg(14.0)),
    )
}

pub fn num_field(ui: &mut Ui, text: &mut String, hint_text: &str, width: f32) -> Response {
    let r = field(ui, text, hint_text, width);
    text.retain(|c| c.is_ascii_digit());
    if text.len() > 6 {
        text.truncate(6);
    }
    r
}

pub fn progress(ui: &mut Ui, done: usize, total: usize) {
    let frac = if total > 0 { done as f32 / total as f32 } else { 0.0 };
    ui.add(
        egui::ProgressBar::new(frac)
            .desired_height(7.0)
            .fill(VIOLET())
            .animate(total == 0),
    );
}

pub fn num_short(n: i64) -> String {
    if n >= 1_000_000 {
        format!("{:.1}M", n as f64 / 1e6)
    } else if n >= 1000 {
        format!("{:.1}K", n as f64 / 1e3)
    } else {
        n.to_string()
    }
}

pub fn num_commas(n: i64) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out
}

pub fn text_width(ui: &Ui, text: &str, font: egui::FontId) -> f32 {
    ui.fonts(|f| f.layout_no_wrap(text.to_string(), font, Color32::WHITE).size().x)
}

/// Shorten `s` with an ellipsis so it fits `w` pixels.
pub fn fit(ui: &Ui, s: &str, font: egui::FontId, w: f32) -> String {
    if text_width(ui, s, font.clone()) <= w {
        return s.to_string();
    }
    let chars: Vec<char> = s.chars().collect();
    let mut n = chars.len();
    while n > 1 {
        n -= 1;
        let t: String = chars[..n].iter().collect::<String>() + "…";
        if text_width(ui, &t, font.clone()) <= w {
            return t;
        }
    }
    "…".to_string()
}

/// Keep at most `n` characters (not bytes) of `s`.
pub fn clip(s: &mut String, n: usize) {
    if s.chars().count() > n {
        *s = s.chars().take(n).collect();
    }
}

/// An on/off switch with a label. Returns true when it was flipped this frame.
pub fn switch(ui: &mut Ui, on: &mut bool, text: &str) -> bool {
    let mut flipped = false;
    ui.horizontal(|ui| {
        let (r, resp) = ui.allocate_exact_size(egui::vec2(44.0, 24.0), Sense::click());
        if resp.clicked() {
            *on = !*on;
            flipped = true;
        }
        let t = ui.ctx().animate_bool_with_time(resp.id, *on, 0.12);
        let p = ui.painter();
        p.rect_filled(r, 12.0, lerp(PANEL2(), VIOLET(), t));
        p.rect_stroke(r, 12.0, Stroke::new(1.0_f32, if *on { primary_edge() } else { LINE() }));
        let x = r.left() + 12.0 + (r.width() - 24.0) * t;
        p.circle_filled(egui::pos2(x, r.center().y), 8.5, if *on { ON_PRIMARY() } else { MUTED() });
        resp.on_hover_cursor(egui::CursorIcon::PointingHand);
        ui.label(med(text, 14.5));
    });
    flipped
}

/// Choosing how much memory the game may use: "Unlimited" or a custom amount in GB that can never
/// be more than this computer has. `mem` is in MB; 0 means unlimited.
pub fn memory_picker(ui: &mut Ui, mem: &mut i64, width: f32) {
    let total = crate::util::total_ram_mb();
    let max_gb = total as f64 / 1024.0;
    let nice = |gb: f64| {
        if (gb - gb.round()).abs() < 0.05 {
            format!("{} GB", gb.round() as i64)
        } else {
            format!("{:.1} GB", gb)
        }
    };
    ui.horizontal(|ui| {
        for (title, custom) in [("Unlimited", false), ("Custom", true)] {
            let on = (*mem != 0) == custom;
            let b = egui::Button::new(med(title, 13.5).color(if on { TEXT() } else { MUTED() }))
                .fill(if on { alpha(VIOLET(), 0.2) } else { overlay(0.04) })
                .stroke(Stroke::new(if on { 1.5_f32 } else { 1.0_f32 }, if on { VIOLET() } else { LINE() }))
                .rounding(18.0)
                .min_size(egui::vec2(0.0, 34.0));
            if ui.add(b).clicked() && !on {
                *mem = if custom { (4096).min(total) } else { 0 };
            }
        }
    });
    if *mem == 0 {
        hint(ui, &format!("The game may use as much memory as it needs, up to all {} in this computer.", nice(max_gb)));
        return;
    }
    let mut gb = (*mem as f64 / 1024.0).clamp(0.5, max_gb);
    ui.horizontal(|ui| {
        // typing a number above what the computer has brings it back down to that amount
        ui.add(egui::DragValue::new(&mut gb).range(0.5..=max_gb).speed(0.05).max_decimals(1).suffix(" GB"));
        ui.label(reg(format!("of {} in this computer", nice(max_gb)), 13.0).color(MUTED()));
    });
    ui.spacing_mut().slider_width = (width - 10.0).max(80.0);
    ui.add(egui::Slider::new(&mut gb, 0.5..=max_gb).step_by(0.5).show_value(false));
    *mem = ((gb * 1024.0).round() as i64).clamp(512, total.max(512));
}

/// A wide card that leads one level deeper (an icon, a title, one line about it and an arrow).
/// `icon` paints a 24px picture with its top-left corner at the position it is given.
/// Returns true when it was clicked.
pub fn nav_card(ui: &mut Ui, width: f32, id: impl std::hash::Hash, title: &str, blurb: &str, icon: impl FnOnce(&egui::Painter, egui::Pos2)) -> bool {
    let (r, _) = ui.allocate_exact_size(egui::vec2(width, 88.0), Sense::hover());
    let resp = ui.interact(r, egui::Id::new(id), Sense::click());
    let hot = resp.hovered();
    let p = ui.painter();
    p.rect_filled(r, 18.0, if hot { PANEL2() } else { PANEL() });
    p.rect_stroke(r, 18.0, Stroke::new(1.0_f32, if hot { line_hot() } else { LINE() }));
    let ib = egui::Rect::from_min_size(egui::pos2(r.left() + 20.0, r.center().y - 25.0), egui::vec2(50.0, 50.0));
    p.rect_filled(ib, 14.0, alpha(VIOLET(), 0.16));
    icon(p, egui::pos2(ib.center().x - 12.0, ib.center().y - 12.0));
    p.text(egui::pos2(ib.right() + 18.0, r.center().y - 11.0), egui::Align2::LEFT_CENTER, title, font_bold(17.0), TEXT());
    p.text(egui::pos2(ib.right() + 18.0, r.center().y + 12.0), egui::Align2::LEFT_CENTER, blurb, font_reg(13.0), MUTED());
    // an arrow that says "go deeper"
    let c = egui::pos2(r.right() - 28.0, r.center().y);
    let st = Stroke::new(2.0_f32, if hot { TEXT() } else { MUTED() });
    p.line_segment([c + egui::vec2(-3.0, -6.0), c + egui::vec2(3.0, 0.0)], st);
    p.line_segment([c + egui::vec2(3.0, 0.0), c + egui::vec2(-3.0, 6.0)], st);
    ui.add_space(2.0);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}
