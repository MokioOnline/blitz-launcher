//! Launcher / Client mode: the brand header with its animated switch, and the client pages.

use eframe::egui::{self, Color32, Id, Margin, Response, Sense, Stroke, Ui};

use super::theme::*;
use super::widgets::*;
use super::{Cx, Mode, View};

/* ------------------------------------------------------------------ */
/* State                                                               */
/* ------------------------------------------------------------------ */

#[derive(Clone, Copy, PartialEq)]
pub enum ClientTab {
    Overview,
    Modules,
}

pub struct Module {
    pub name: &'static str,
    pub desc: &'static str,
    pub on: bool,
}

pub struct ClientState {
    pub tab: ClientTab,
    pub modules: Vec<Module>,
}

impl ClientState {
    pub fn new() -> ClientState {
        let m = |name, desc, on| Module { name, desc, on };
        ClientState {
            tab: ClientTab::Overview,
            modules: vec![
                m("FPS display", "Shows your frame rate in a corner of the screen.", true),
                m("Keystrokes", "On-screen WASD, space and mouse buttons as you press them.", true),
                m("CPS counter", "Clicks per second for both mouse buttons.", false),
                m("Zoom", "Hold a key to zoom in smoothly, release to snap back.", true),
                m("Toggle sprint", "Tap once to keep sprinting instead of holding the key.", false),
                m("Armor status", "Durability of worn armor and your held item at a glance.", false),
                m("Coordinates", "Your position and facing direction, always visible.", false),
                m("Ping display", "Latency to the server you are connected to.", false),
            ],
        }
    }

    fn enabled(&self) -> usize {
        self.modules.iter().filter(|m| m.on).count()
    }
}

/// Colour that belongs to a mode: violet for the launcher, hot red-pink for the client.
fn mode_color(e: f32) -> Color32 {
    lerp(VIOLET, rgb(0xf0345f), e)
}

fn glow(c: Color32, a: u8) -> Color32 {
    Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), a)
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

/// Logo, wordmark and the Launcher / Client switch. Replaces the plain logo at the top of the sidebar.
pub fn draw_brand(ui: &mut Ui, cx: &mut Cx) {
    let target = if cx.st.mode == Mode::Client { 1.0 } else { 0.0 };
    let t = ui.ctx().animate_value_with_time(Id::new("mode-anim"), target, 0.24);
    let e = t * t * (3.0 - 2.0 * t); // smoothstep
    let accent = mode_color(e);

    // --- logo + wordmark ---
    ui.horizontal(|ui| {
        let (r, _) = ui.allocate_exact_size(egui::vec2(48.0, 48.0), Sense::hover());
        let p = ui.painter();
        p.circle_filled(r.center(), 26.0, glow(accent, 26));
        p.circle_filled(r.center(), 24.0, glow(accent, 30));
        p.circle_stroke(r.center(), 23.0, Stroke::new(1.8_f32, accent));
        let inner = egui::Rect::from_center_size(r.center(), egui::vec2(40.0, 40.0));
        egui::Image::new((cx.st.logo.id(), inner.size())).rounding(20.0).paint_at(ui, inner);

        ui.add_space(2.0);
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            ui.add_space(3.0);
            ui.label(bold("Blitz", 25.0).color(ACCENT));
            let cap = if cx.st.mode == Mode::Client { "CLIENT MODE" } else { "LAUNCHER MODE" };
            ui.label(med(cap, 10.0).color(accent));
        });
    });
    ui.add_space(12.0);

    // --- segmented switch ---
    let w = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(egui::vec2(w, 42.0), Sense::hover());
    let p = ui.painter().clone();
    p.rect_filled(rect, 15.0, FIELD_BG);
    p.rect_stroke(rect, 15.0, Stroke::new(1.0_f32, LINE));

    let pad = 4.0;
    let half = (w - pad * 2.0) / 2.0;
    let thumb = egui::Rect::from_min_size(
        egui::pos2(rect.left() + pad + half * e, rect.top() + pad),
        egui::vec2(half, rect.height() - pad * 2.0),
    );
    for i in (1..=3).rev() {
        p.rect_filled(thumb.expand(i as f32 * 2.2), 11.0 + i as f32 * 2.2, glow(accent, 16));
    }
    p.rect_filled(thumb, 11.0, accent);
    p.rect_stroke(thumb, 11.0, Stroke::new(1.0_f32, lerp(accent, Color32::WHITE, 0.4)));
    // a soft sheen across the top half of the thumb
    let sheen = egui::Rect::from_min_size(thumb.min + egui::vec2(3.0, 2.0), egui::vec2(thumb.width() - 6.0, thumb.height() * 0.42));
    p.rect_filled(sheen, 9.0, Color32::from_rgba_unmultiplied(255, 255, 255, 22));

    let items = [("Launcher", "library", Mode::Launcher), ("Client", "client", Mode::Client)];
    let mut clicked: Option<Mode> = None;
    for (i, (label, icon, m)) in items.iter().enumerate() {
        let cell = egui::Rect::from_min_size(
            egui::pos2(rect.left() + pad + half * i as f32, rect.top() + pad),
            egui::vec2(half, rect.height() - pad * 2.0),
        );
        let resp = ui.interact(cell, Id::new(("mode-half", i)), Sense::click());
        let sel = if i == 0 { 1.0 - e } else { e };
        if resp.hovered() && sel < 0.5 {
            p.rect_filled(cell, 11.0, rgba(0xffffff, 0.06));
        }
        let col = lerp(MUTED, Color32::WHITE, if resp.hovered() { sel.max(0.7) } else { sel });
        let font = font_bold(13.5);
        let tw = text_width(ui, label, font.clone());
        let total = 20.0 + 6.0 + tw;
        let x0 = cell.center().x - total / 2.0;
        super::draw_icon(&p, icon, x0, cell.center().y - 10.0, col);
        p.text(egui::pos2(x0 + 26.0, cell.center().y), egui::Align2::LEFT_CENTER, label, font, col);
        let tip = if *m == Mode::Client { "Switch to Client mode  (Ctrl+M)" } else { "Switch to Launcher mode  (Ctrl+M)" };
        if resp.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(tip).clicked() {
            clicked = Some(*m);
        }
    }
    if let Some(m) = clicked {
        set_mode(cx, m);
    }
}

/// Ctrl+M flips between the two modes from anywhere.
pub fn handle_shortcut(cx: &mut Cx) {
    if cx.ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::M)) {
        let to = if cx.st.mode == Mode::Client { Mode::Launcher } else { Mode::Client };
        set_mode(cx, to);
    }
}

/* ------------------------------------------------------------------ */
/* Client pages                                                        */
/* ------------------------------------------------------------------ */

pub fn draw_client(ui: &mut Ui, cx: &mut Cx) {
    match cx.st.client.tab {
        ClientTab::Overview => draw_overview(ui, cx),
        ClientTab::Modules => draw_modules(ui, cx),
    }
}

fn draw_overview(ui: &mut Ui, cx: &mut Cx) {
    let w = ui.available_width();
    page_header(ui, "Blitz Client", "A lightweight in-game client with the tools you actually use.");

    // hero card
    let hero_w = w.min(820.0);
    centered(ui, hero_w, |ui, w| {
        let top = ui.cursor().top();
        let resp = egui::Frame::none()
            .fill(PANEL)
            .rounding(20.0)
            .stroke(Stroke::new(1.0_f32, LINE))
            .inner_margin(Margin::same(26.0))
            .show(ui, |ui| {
                ui.set_width((w - 54.0).max(100.0));
                ui.horizontal(|ui| {
                    tag(ui, "IN DEVELOPMENT", rgba(0xf0345f, 0.16), rgb(0xff7b96));
                    tag(ui, "Preview", rgba(0x8b5cf6, 0.18), ACCENT);
                });
                ui.add_space(8.0);
                ui.label(bold("Play with Blitz Client", 26.0));
                ui.add_space(2.0);
                ui.label(
                    reg(
                        "Client mode is the in-game side of Blitz: HUD modules, zoom, keystrokes and more. \
                         Your launcher, instances and account stay exactly where they are. Flip back any time \
                         with the switch at the top left or Ctrl+M.",
                        14.0,
                    )
                    .color(MUTED),
                );
                ui.add_space(14.0);
                ui.horizontal(|ui| {
                    if btn(ui, "Configure modules", Kind::Primary, true, egui::vec2(190.0, 44.0)).clicked() {
                        cx.st.client.tab = ClientTab::Modules;
                    }
                    if btn(ui, "Back to Launcher", Kind::Ghost, true, egui::vec2(170.0, 44.0)).clicked() {
                        set_mode(cx, Mode::Launcher);
                    }
                });
            });
        // gradient edge along the top of the card
        let r = resp.response.rect;
        let n = 64;
        let sw = (r.width() - 40.0) / n as f32;
        for i in 0..n {
            let t = (i as f32 + 0.5) / n as f32;
            let col = if t < 0.5 { lerp(RED, VIOLET, t * 2.0) } else { lerp(VIOLET, BLUE, (t - 0.5) * 2.0) };
            let seg = egui::Rect::from_min_size(egui::pos2(r.left() + 20.0 + sw * i as f32, top), egui::vec2(sw + 0.6, 2.5));
            ui.painter().rect_filled(seg, 0.0, col);
        }
    });
    ui.add_space(18.0);

    // stat cards
    let enabled = cx.st.client.enabled();
    let total = cx.st.client.modules.len();
    centered(ui, hero_w, |ui, w| {
        let gap = 14.0;
        let cw = ((w - gap * 2.0) / 3.0).floor();
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            stat_card(ui, cw, "Modules enabled", &format!("{} / {}", enabled, total), GREEN);
            stat_card(ui, cw, "Status", "Preview", AMBER);
            stat_card(ui, cw, "Switch modes", "Ctrl + M", ACCENT);
        });
    });
}

fn stat_card(ui: &mut Ui, w: f32, title: &str, value: &str, col: Color32) {
    ui.allocate_ui_with_layout(egui::vec2(w, 0.0), egui::Layout::top_down(egui::Align::Min), |ui| {
        egui::Frame::none()
            .fill(PANEL)
            .rounding(16.0)
            .stroke(Stroke::new(1.0_f32, LINE))
            .inner_margin(Margin::same(16.0))
            .show(ui, |ui| {
                ui.set_width(w - 34.0);
                ui.spacing_mut().item_spacing.y = 4.0;
                ui.label(reg(title, 12.5).color(MUTED));
                ui.label(bold(value, 21.0).color(col));
            });
    });
}

fn draw_modules(ui: &mut Ui, cx: &mut Cx) {
    let w = ui.available_width();
    page_header(ui, "Modules", "Switch on the HUD tools you want in game.");
    let gap = 16.0;
    let cw = 300.0;
    let (cols, used) = grid_width(w, cw, gap);
    centered(ui, used + 2.0, |ui, _| {
        let n = cx.st.client.modules.len();
        let mut i = 0;
        while i < n {
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                for j in i..(i + cols).min(n) {
                    ui.allocate_ui_with_layout(egui::vec2(cw, 0.0), egui::Layout::top_down(egui::Align::Min), |ui| {
                        module_card(ui, &mut cx.st.client.modules[j], cw);
                    });
                }
            });
            ui.add_space(gap - 10.0);
            i += cols;
        }
        ui.add_space(4.0);
        hint(ui, "Preview: module choices last for this session only until the client itself ships.");
    });
}

fn module_card(ui: &mut Ui, m: &mut Module, w: f32) {
    let stroke = if m.on { rgb(0x5b57a8) } else { LINE };
    let fill = if m.on { rgb(0x16153a) } else { PANEL };
    egui::Frame::none()
        .fill(fill)
        .rounding(14.0)
        .stroke(Stroke::new(1.0_f32, stroke))
        .inner_margin(Margin::same(16.0))
        .show(ui, |ui| {
            ui.set_width(w - 34.0);
            ui.spacing_mut().item_spacing = egui::vec2(8.0, 6.0);
            ui.horizontal(|ui| {
                ui.label(bold(m.name, 15.0));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    toggle(ui, &mut m.on);
                });
            });
            ui.label(reg(m.desc, 12.5).color(MUTED));
        });
}

/// A small animated on/off switch.
fn toggle(ui: &mut Ui, on: &mut bool) -> Response {
    let (rect, mut resp) = ui.allocate_exact_size(egui::vec2(42.0, 24.0), Sense::click());
    if resp.clicked() {
        *on = !*on;
        resp.mark_changed();
    }
    let t = ui.ctx().animate_bool_with_time(resp.id, *on, 0.15);
    let track = lerp(rgb(0x2a2852), VIOLET, t);
    let p = ui.painter();
    p.rect_filled(rect, 12.0, track);
    let x = rect.left() + 12.0 + (rect.width() - 24.0) * t;
    p.circle_filled(egui::pos2(x, rect.center().y), 9.0, Color32::WHITE);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}
