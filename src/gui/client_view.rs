//! Launcher / Client mode: the brand header with its animated switch, the client sidebar,
//! and the client pages (see the submodules). Client settings are saved to `client.json`.

mod appearance;
mod controls;
mod crosshair;
pub mod data;
mod hud;
mod modules;
mod overview;
mod performance;
mod preview;
mod profiles;
mod ui;

use std::path::{Path, PathBuf};

use eframe::egui::{self, Color32, Id, Sense, Stroke, Ui};

use super::theme::*;
use super::widgets::*;
use super::{Cx, Mode, View};
use data::Store;
use ui::{acc, set_acc};

/* ------------------------------------------------------------------ */
/* State                                                               */
/* ------------------------------------------------------------------ */

#[derive(Clone, Copy, PartialEq)]
pub enum ClientTab {
    Overview,
    Modules,
    Hud,
    Crosshair,
    Appearance,
    Controls,
    Performance,
    Profiles,
}

const TABS: [(ClientTab, &str, &str); 8] = [
    (ClientTab::Overview, "client", "Overview"),
    (ClientTab::Modules, "mods", "Modules"),
    (ClientTab::Hud, "hud", "HUD editor"),
    (ClientTab::Crosshair, "crosshair", "Crosshair"),
    (ClientTab::Appearance, "palette", "Appearance"),
    (ClientTab::Controls, "keys", "Controls"),
    (ClientTab::Performance, "gauge", "Performance"),
    (ClientTab::Profiles, "layers", "Profiles"),
];

/// Everything that only lives while the window is open.
pub struct Ux {
    pub tab: ClientTab,
    pub sel_module: String,
    pub search: String,
    pub cat: usize,
    pub hud_sel: Option<String>,
    pub rebinding: Option<String>,
    pub import_text: String,
    pub rename: Option<(usize, String)>,
    pub reset_armed: Option<f64>,
    pub cross_bg: usize,
    pub cross_anim: bool,
    pub cross_hit: bool,
    pub cross_zoom: bool,
    /// What the last launch did with each optimization mod (refreshed while in client mode).
    pub opt_report: Vec<crate::blitzclient::OptStatus>,
    /// Whether this computer has a Vulkan loader (decides what "Automatic" renderer means).
    pub vulkan: bool,
    last_pull: f64,
    last_json: String,
    path: PathBuf,
}

pub struct ClientState {
    pub store: Store,
    pub ux: Ux,
}

impl ClientState {
    /// Load the saved settings from the Blitz folder (or start with the defaults).
    pub fn load(root: &Path) -> ClientState {
        let path = root.join("client.json");
        let store = Store::load(&path);
        set_acc(store.cfg().appearance.accent);
        let last_json = serde_json::to_string(&store).unwrap_or_default();
        ClientState {
            store,
            ux: Ux {
                tab: ClientTab::Overview,
                sel_module: String::new(),
                search: String::new(),
                cat: 0,
                hud_sel: None,
                rebinding: None,
                import_text: String::new(),
                rename: None,
                reset_armed: None,
                cross_bg: 0,
                cross_anim: false,
                cross_hit: false,
                cross_zoom: false,
                opt_report: Vec::new(),
                vulkan: crate::blitzclient::vulkan_supported(),
                last_pull: 0.0,
                last_json,
                path,
            },
        }
    }

    /// Once per frame: apply the accent colour, save whenever something changed (not while a slider
    /// or module is being dragged, so the disk is not hammered), and in client mode pick up
    /// changes made in the in-game menu.
    fn tick(&mut self, ctx: &egui::Context, h: &super::state::Handle, client_mode: bool) {
        set_acc(self.store.cfg().appearance.accent);
        if client_mode {
            let now = ctx.input(|i| i.time);
            if now - self.ux.last_pull > 3.0 {
                self.ux.last_pull = now;
                self.ux.opt_report = h.app.client_report();
                if let Some(json) = h.app.client_pull() {
                    if let Ok(mut c) = serde_json::from_str::<data::Config>(&json) {
                        c.normalize();
                        *self.store.cfg_mut() = c;
                        h.toast("Applied the changes you made in game.", false);
                    }
                }
            }
            ctx.request_repaint_after(std::time::Duration::from_secs(3));
        }
        if ctx.input(|i| i.pointer.any_down()) {
            return;
        }
        let json = serde_json::to_string(&self.store).unwrap_or_default();
        if json != self.ux.last_json {
            self.store.save(&self.ux.path);
            self.ux.last_json = json;
        }
    }
}

/// Colour that belongs to a mode: violet for the launcher, the client accent for the client.
fn mode_color(e: f32) -> Color32 {
    lerp(VIOLET, acc(), e)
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
/* Sidebar + pages                                                     */
/* ------------------------------------------------------------------ */

/// The client's navigation, shown in the sidebar under the brand header.
pub fn draw_nav(ui: &mut Ui, cx: &mut Cx) {
    let room = (ui.available_height() - 150.0).max(120.0);
    egui::ScrollArea::vertical().max_height(room).auto_shrink([false, true]).show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 3.0;
        for (tab, icon, label) in TABS {
            let active = cx.st.view == View::Client && cx.st.client.ux.tab == tab;
            if ui::client_nav(ui, icon, label, active) {
                cx.st.view = View::Client;
                cx.st.client.ux.tab = tab;
            }
        }
    });
}

pub fn draw_client(ui: &mut Ui, cx: &mut Cx) {
    match cx.st.client.ux.tab {
        ClientTab::Overview => overview::draw(ui, cx),
        ClientTab::Modules => modules::draw(ui, cx),
        ClientTab::Hud => hud::draw(ui, cx),
        ClientTab::Crosshair => crosshair::draw(ui, cx),
        ClientTab::Appearance => appearance::draw(ui, cx),
        ClientTab::Controls => controls::draw(ui, cx),
        ClientTab::Performance => performance::draw(ui, cx),
        ClientTab::Profiles => profiles::draw(ui, cx),
    }
}
