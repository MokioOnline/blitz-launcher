//! Appearance: accent colour, HUD text, backgrounds, fonts and editor behaviour.

use eframe::egui::{self, Ui};

use super::data::*;
use super::preview::mini_hud;
use super::ui::*;
use super::ClientState;
use crate::gui::theme::*;
use crate::gui::widgets::*;
use crate::gui::Cx;

pub fn draw(ui: &mut Ui, cx: &mut Cx) {
    page_header(ui, "Appearance", "Make the client look like yours.");
    let ClientState { store, .. } = &mut cx.st.client;
    let cfg = store.cfg_mut();
    let w = ui.available_width();
    let cw = w.min(760.0);
    centered(ui, cw, |ui, cw| {
        ui.label(med("Live preview", 13.0).color(MUTED));
        mini_hud(ui, cw, cfg);
        ui.add_space(6.0);
        let a = &mut cfg.appearance;

        panel(ui, cw, false, |ui| {
            ui.spacing_mut().item_spacing = egui::vec2(10.0, 8.0);
            panel_title(ui, "Client colour", false);
            color_row(ui, "Accent", "Used for the mode switch, toggles and highlights.", &mut a.accent);
            if btn(ui, "Reset accent", Kind::Ghost, true, egui::vec2(130.0, 32.0)).clicked() {
                a.accent = Appearance::default().accent;
            }
        });
        ui.add_space(12.0);

        panel(ui, cw, false, |ui| {
            ui.spacing_mut().item_spacing = egui::vec2(10.0, 8.0);
            panel_title(ui, "HUD text", false);
            toggle_row(ui, "Rainbow text", "Cycles through colours.", &mut a.chroma);
            if a.chroma {
                slider_row(ui, "Rainbow speed", "", &mut a.chroma_speed, 0.1..=4.0, "x", 1);
            } else {
                color_row(ui, "Text colour", "Default for every module.", &mut a.text_color);
            }
            choice_row(ui, "Font weight", "", &mut a.font, &["Regular", "Medium", "Bold"]);
            toggle_row(ui, "Text shadow", "", &mut a.text_shadow);
            divider(ui);
            slider_row(ui, "HUD size", "Scales every module at once.", &mut a.hud_scale, 0.5..=2.0, "x", 2);
            slider_row(ui, "HUD opacity", "", &mut a.hud_opacity, 0.1..=1.0, "", 2);
        });
        ui.add_space(12.0);

        panel(ui, cw, false, |ui| {
            ui.spacing_mut().item_spacing = egui::vec2(10.0, 8.0);
            panel_title(ui, "Module boxes", false);
            toggle_row(ui, "Background", "A box behind each module.", &mut a.bg);
            if a.bg {
                color_row(ui, "Background colour", "", &mut a.bg_color);
                slider_row(ui, "Background opacity", "", &mut a.bg_opacity, 0.0..=1.0, "", 2);
            }
            slider_row(ui, "Corner radius", "", &mut a.corner, 0.0..=14.0, " px", 1);
            slider_row(ui, "Padding", "", &mut a.padding, 0.0..=14.0, " px", 1);
            toggle_row(ui, "Border", "", &mut a.border);
            if a.border {
                color_row(ui, "Border colour", "", &mut a.border_color);
                slider_row(ui, "Border width", "", &mut a.border_width, 0.5..=4.0, " px", 1);
            }
        });
        ui.add_space(12.0);

        panel(ui, cw, false, |ui| {
            ui.spacing_mut().item_spacing = egui::vec2(10.0, 8.0);
            panel_title(ui, "Editor and menu", false);
            toggle_row(ui, "Snap to grid", "While dragging in the HUD editor.", &mut a.snap_grid);
            if a.snap_grid {
                slider_row(ui, "Grid size", "", &mut a.grid_size, 2.0..=32.0, " px", 0);
            }
            toggle_row(ui, "Centre guides", "", &mut a.show_guides);
            toggle_row(ui, "Blur behind menus", "", &mut a.menu_blur);
            toggle_row(ui, "Menu animations", "", &mut a.menu_anim);
        });
        ui.add_space(12.0);
        if btn(ui, "Reset appearance to defaults", Kind::Ghost, true, egui::vec2(240.0, 40.0)).clicked() {
            *a = Appearance::default();
        }
    });
}
