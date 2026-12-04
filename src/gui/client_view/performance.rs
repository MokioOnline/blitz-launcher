//! Performance and video settings with one-click presets.

use eframe::egui::{self, Sense, Ui};

use super::data::*;
use super::ui::*;
use super::ClientState;
use crate::gui::theme::*;
use crate::gui::widgets::*;
use crate::gui::Cx;

/// A rough 0..1 guess of how heavy the current video settings are. Only a hint.
fn load(p: &Perf) -> f32 {
    let mut l = p.render_distance / 32.0 * 0.35 + p.sim_distance / 32.0 * 0.1 + p.entity_distance / 500.0 * 0.1;
    l += [0.12, 0.06, 0.0][p.particles.min(2)];
    l += [0.08, 0.04, 0.0][p.clouds.min(2)];
    l += [0.0, 0.04, 0.1][p.smooth_light.min(2)];
    l += p.biome_blend / 15.0 * 0.06 + p.mipmap / 4.0 * 0.04;
    l += [p.anim_water, p.anim_lava, p.anim_fire, p.anim_portal].iter().filter(|b| **b).count() as f32 * 0.01;
    l.clamp(0.0, 1.0)
}

pub fn draw(ui: &mut Ui, cx: &mut Cx) {
    page_header(ui, "Performance", "Trade visuals for frames, or the other way round.");
    let ClientState { store, .. } = &mut cx.st.client;
    let p = &mut store.cfg_mut().perf;
    let w = ui.available_width();
    let cw = w.min(760.0);
    centered(ui, cw, |ui, cw| {
        panel(ui, cw, false, |ui| {
            ui.spacing_mut().item_spacing = egui::vec2(10.0, 8.0);
            panel_title(ui, "Presets", false);
            ui.horizontal(|ui| {
                if abtn(ui, "Max FPS", Kind::Primary, egui::vec2(120.0, 38.0)).clicked() {
                    *p = Perf::preset(0);
                }
                if btn(ui, "Balanced", Kind::Ghost, true, egui::vec2(120.0, 38.0)).clicked() {
                    *p = Perf::preset(1);
                }
                if btn(ui, "Quality", Kind::Ghost, true, egui::vec2(120.0, 38.0)).clicked() {
                    *p = Perf::preset(2);
                }
            });
            ui.add_space(4.0);
            let l = load(p);
            ui.horizontal(|ui| {
                ui.label(med("Estimated load", 13.0).color(MUTED));
                ui.label(reg(if l < 0.35 { "light" } else if l < 0.65 { "medium" } else { "heavy" }, 13.0).color(TEXT));
            });
            let (r, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 8.0), Sense::hover());
            ui.painter().rect_filled(r, 4.0, FIELD_BG);
            let fill = egui::Rect::from_min_size(r.min, egui::vec2(r.width() * l, r.height()));
            let bar = if l < 0.5 { lerp(GREEN, AMBER, l * 2.0) } else { lerp(AMBER, DANGER, (l - 0.5) * 2.0) };
            ui.painter().rect_filled(fill, 4.0, bar);
            hint(ui, "A rough guide from your settings, not a measurement.");
        });
        ui.add_space(12.0);

        panel(ui, cw, false, |ui| {
            ui.spacing_mut().item_spacing = egui::vec2(10.0, 8.0);
            panel_title(ui, "Frame rate", false);
            choice_row(ui, "FPS limit", "", &mut p.fps_cap, &FPS_CAPS);
            toggle_row(ui, "VSync", "Smoother picture, a little more delay.", &mut p.vsync);
            toggle_row(ui, "Limit FPS when unfocused", "Saves power in the background.", &mut p.unfocused_limit);
            if p.unfocused_limit {
                slider_row(ui, "Background FPS", "", &mut p.unfocused_fps, 5.0..=60.0, "", 0);
            }
            toggle_row(ui, "Fast math", "Quicker maths, tiny visual differences.", &mut p.fast_math);
        });
        ui.add_space(12.0);

        panel(ui, cw, false, |ui| {
            ui.spacing_mut().item_spacing = egui::vec2(10.0, 8.0);
            panel_title(ui, "World", false);
            slider_row(ui, "Render distance", "", &mut p.render_distance, 2.0..=32.0, " chunks", 0);
            slider_row(ui, "Simulation distance", "", &mut p.sim_distance, 5.0..=32.0, " chunks", 0);
            slider_row(ui, "Entity distance", "", &mut p.entity_distance, 50.0..=500.0, "%", 0);
            toggle_row(ui, "Entity culling", "Skip entities you cannot see.", &mut p.entity_cull);
            choice_row(ui, "Particles", "", &mut p.particles, &["All", "Decreased", "Minimal"]);
            choice_row(ui, "Clouds", "", &mut p.clouds, &["Fancy", "Fast", "Off"]);
            choice_row(ui, "Smooth lighting", "", &mut p.smooth_light, &["Off", "Minimum", "Maximum"]);
            slider_row(ui, "Biome blend", "", &mut p.biome_blend, 0.0..=15.0, " blocks", 0);
            slider_row(ui, "Mipmap levels", "", &mut p.mipmap, 0.0..=4.0, "", 0);
        });
        ui.add_space(12.0);

        panel(ui, cw, false, |ui| {
            ui.spacing_mut().item_spacing = egui::vec2(10.0, 8.0);
            panel_title(ui, "Animated textures", false);
            toggle_row(ui, "Water", "", &mut p.anim_water);
            toggle_row(ui, "Lava", "", &mut p.anim_lava);
            toggle_row(ui, "Fire", "", &mut p.anim_fire);
            toggle_row(ui, "Nether portal", "", &mut p.anim_portal);
        });
        ui.add_space(12.0);

        panel(ui, cw, false, |ui| {
            ui.spacing_mut().item_spacing = egui::vec2(10.0, 8.0);
            panel_title(ui, "View", false);
            slider_row(ui, "Field of view", "", &mut p.fov, 30.0..=110.0, "°", 0);
            toggle_row(ui, "FOV effects", "Sprinting and speed change your view.", &mut p.fov_effects);
            choice_row(ui, "Menu scale", "", &mut p.gui_scale, &["Auto", "1x", "2x", "3x", "4x"]);
            slider_row(ui, "Brightness", "", &mut p.brightness, 0.0..=100.0, "%", 0);
            toggle_row(ui, "View bobbing", "", &mut p.view_bobbing);
        });
    });
}
