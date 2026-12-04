//! Controls: click a key to rebind it, plus mouse options.

use eframe::egui::{self, Color32, Sense, Stroke, Ui};

use super::data::*;
use super::ui::*;
use super::ClientState;
use crate::gui::theme::*;
use crate::gui::widgets::*;
use crate::gui::Cx;

/// The first key pressed this frame, if any.
fn pressed_key(ui: &Ui) -> Option<egui::Key> {
    ui.input(|i| {
        i.events.iter().find_map(|e| match e {
            egui::Event::Key { key, pressed: true, repeat: false, .. } => Some(*key),
            _ => None,
        })
    })
}

pub fn draw(ui: &mut Ui, cx: &mut Cx) {
    page_header(ui, "Controls", "Rebind the client's keys and tune mouse input.");
    let ClientState { store, ux } = &mut cx.st.client;
    let cfg = store.cfg_mut();
    let w = ui.available_width();
    let cw = w.min(760.0);

    // capture a key for the row being rebound
    if let Some(id) = ux.rebinding.clone() {
        if let Some(k) = pressed_key(ui) {
            match k {
                egui::Key::Escape => {}
                egui::Key::Backspace | egui::Key::Delete => {
                    cfg.keys.insert(id, "None".into());
                }
                other => {
                    cfg.keys.insert(id, other.name().to_string());
                }
            }
            ux.rebinding = None;
        }
    }

    centered(ui, cw, |ui, cw| {
        panel(ui, cw, false, |ui| {
            ui.spacing_mut().item_spacing = egui::vec2(10.0, 6.0);
            panel_title(ui, "Keybinds", false);
            hint(ui, "Click a key, then press the new one. Esc cancels, Backspace clears.");
            ui.add_space(4.0);
            let keys_now = cfg.keys.clone();
            for (id, label, def_key) in KEYS {
                let cur = cfg.keys.get(*id).cloned().unwrap_or_else(|| def_key.to_string());
                let clash = cur != "None" && keys_now.iter().any(|(k, v)| k != id && *v == cur);
                let waiting = ux.rebinding.as_deref() == Some(*id);
                row(ui, label, "", |ui| {
                    if cur != *def_key && !waiting && ui.small_button("Reset").clicked() {
                        cfg.keys.insert(id.to_string(), def_key.to_string());
                    }
                    let text = if waiting { "Press a key…".to_string() } else { cur.clone() };
                    let font = font_bold(13.0);
                    let bw = (text_width(ui, &text, font.clone()) + 30.0).max(96.0);
                    let (rect, resp) = ui.allocate_exact_size(egui::vec2(bw, 32.0), Sense::click());
                    let border = if waiting { acc() } else if clash { DANGER } else if resp.hovered() { rgb(0x4a45a0) } else { LINE };
                    let fill = if waiting { with_alpha(acc(), 0.16) } else { FIELD_BG };
                    ui.painter().rect_filled(rect, 10.0, fill);
                    ui.painter().rect_stroke(rect, 10.0, Stroke::new(1.0_f32, border));
                    let col = if cur == "None" && !waiting { MUTED } else { TEXT };
                    ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, text, font, col);
                    let tip = if clash { "Another action uses this key" } else { "Click to rebind" };
                    if resp.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(tip).clicked() {
                        ux.rebinding = if waiting { None } else { Some(id.to_string()) };
                    }
                    if clash {
                        ui.label(reg("in use", 12.0).color(Color32::from_rgb(255, 120, 140)));
                    }
                });
            }
            ui.add_space(6.0);
            if btn(ui, "Reset all keys", Kind::Ghost, true, egui::vec2(150.0, 36.0)).clicked() {
                for (id, _, k) in KEYS {
                    cfg.keys.insert(id.to_string(), k.to_string());
                }
                ux.rebinding = None;
            }
        });
        ui.add_space(12.0);
        panel(ui, cw, false, |ui| {
            ui.spacing_mut().item_spacing = egui::vec2(10.0, 8.0);
            panel_title(ui, "Mouse", false);
            let c = &mut cfg.controls;
            toggle_row(ui, "Raw mouse input", "Ignore operating-system acceleration.", &mut c.raw_input);
            slider_row(ui, "Sensitivity", "", &mut c.sensitivity, 1.0..=200.0, "%", 0);
            toggle_row(ui, "Scale sensitivity while zoomed", "Keeps aim steady when zoomed in.", &mut c.zoom_scales_sens);
            toggle_row(ui, "Invert scroll wheel", "For the hotbar.", &mut c.invert_scroll);
        });
    });
}
