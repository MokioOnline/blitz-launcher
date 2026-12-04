//! Profiles: keep several complete setups, switch between them, share them as text.

use eframe::egui::{self, Ui};

use super::data::*;
use super::ui::*;
use super::ClientState;
use crate::gui::theme::*;
use crate::gui::widgets::*;
use crate::gui::Cx;

enum Act {
    Use(usize),
    StartRename(usize),
    CommitRename,
    Duplicate(usize),
    Delete(usize),
    Export(usize),
}

pub fn draw(ui: &mut Ui, cx: &mut Cx) {
    page_header(ui, "Profiles", "Keep a setup for every playstyle and switch in one click.");
    let h = cx.h.clone();
    let ClientState { store, ux } = &mut cx.st.client;
    let w = ui.available_width();
    let cw = w.min(760.0);
    let mut act: Option<Act> = None;
    let mut create = false;
    let mut import = false;

    centered(ui, cw, |ui, cw| {
        for (i, pr) in store.profiles.iter().enumerate() {
            let active = i == store.active;
            egui::Frame::none()
                .fill(if active { rgb(0x16153a) } else { PANEL })
                .rounding(16.0)
                .stroke(egui::Stroke::new(1.0_f32, if active { acc() } else { LINE }))
                .inner_margin(egui::Margin::same(16.0))
                .show(ui, |ui| {
                    ui.set_width(cw - 34.0);
                    ui.spacing_mut().item_spacing = egui::vec2(8.0, 8.0);
                    ui.horizontal(|ui| {
                        if let Some((ri, text)) = &mut ux.rename {
                            if *ri == i {
                                let r = field(ui, text, "Profile name", 220.0);
                                if r.lost_focus() && ui.input(|inp| inp.key_pressed(egui::Key::Enter)) {
                                    act = Some(Act::CommitRename);
                                }
                                if abtn(ui, "Save", Kind::Primary, egui::vec2(70.0, 34.0)).clicked() {
                                    act = Some(Act::CommitRename);
                                }
                                if btn(ui, "Cancel", Kind::Ghost, true, egui::vec2(80.0, 34.0)).clicked() {
                                    ux.rename = None;
                                }
                                return;
                            }
                        }
                        ui.label(bold(&pr.name, 18.0));
                        if active {
                            tag(ui, "Active", with_alpha(acc(), 0.18), acc());
                        }
                    });
                    hint(ui, &format!("{} modules on  ·  FPS limit {}", pr.cfg.enabled_count(), FPS_CAPS[pr.cfg.perf.fps_cap.min(7)]));
                    ui.horizontal_wrapped(|ui| {
                        if !active && abtn(ui, "Use", Kind::Primary, egui::vec2(70.0, 34.0)).clicked() {
                            act = Some(Act::Use(i));
                        }
                        if btn(ui, "Rename", Kind::Ghost, true, egui::vec2(86.0, 34.0)).clicked() {
                            act = Some(Act::StartRename(i));
                        }
                        if btn(ui, "Duplicate", Kind::Ghost, true, egui::vec2(96.0, 34.0)).clicked() {
                            act = Some(Act::Duplicate(i));
                        }
                        if btn(ui, "Copy as text", Kind::Ghost, true, egui::vec2(110.0, 34.0)).clicked() {
                            act = Some(Act::Export(i));
                        }
                        if store.profiles.len() > 1 && btn(ui, "Delete", Kind::Danger, true, egui::vec2(80.0, 34.0)).clicked() {
                            act = Some(Act::Delete(i));
                        }
                    });
                });
            ui.add_space(4.0);
        }
        if abtn(ui, "+ New profile", Kind::Primary, egui::vec2(160.0, 42.0)).clicked() {
            create = true;
        }
        ui.add_space(14.0);
        panel(ui, cw, false, |ui| {
            ui.spacing_mut().item_spacing = egui::vec2(10.0, 8.0);
            panel_title(ui, "Import a profile", false);
            hint(ui, "Paste text copied with “Copy as text” from you or a friend.");
            field(ui, &mut ux.import_text, "Paste profile text here", ui.available_width());
            if btn(ui, "Import", Kind::Ghost, !ux.import_text.trim().is_empty(), egui::vec2(110.0, 36.0)).clicked() {
                import = true;
            }
        });
        ui.add_space(8.0);
        hint(ui, "Everything is saved automatically as client.json in your Blitz folder.");
    });

    // changes are applied after drawing so the list is never edited while it is shown
    if let Some(a) = act {
        match a {
            Act::Use(i) => store.active = i,
            Act::StartRename(i) => ux.rename = Some((i, store.profiles[i].name.clone())),
            Act::CommitRename => {
                if let Some((i, text)) = ux.rename.take() {
                    let name = text.trim().to_string();
                    if !name.is_empty() && !store.profiles.iter().enumerate().any(|(j, p)| j != i && p.name == name) {
                        store.profiles[i].name = name;
                    } else {
                        h.toast("That name is empty or already used.", true);
                        ux.rename = Some((i, text));
                    }
                }
            }
            Act::Duplicate(i) => {
                let name = store.unique_name(&format!("{} copy", store.profiles[i].name));
                let cfg = store.profiles[i].cfg.clone();
                store.profiles.push(Profile { name, cfg });
                store.active = store.profiles.len() - 1;
                h.toast("Profile duplicated.", false);
            }
            Act::Delete(i) => {
                if store.profiles.len() > 1 {
                    store.profiles.remove(i);
                    store.active = store.active.min(store.profiles.len() - 1);
                    if i < store.active {
                        store.active -= 1;
                    }
                }
            }
            Act::Export(i) => match serde_json::to_string(&store.profiles[i].cfg) {
                Ok(s) => {
                    h.ctx.copy_text(s);
                    h.toast("Profile copied. Paste it anywhere to share it.", false);
                }
                Err(_) => h.toast("Could not copy that profile.", true),
            },
        }
    }
    if create {
        let name = store.unique_name("New profile");
        store.profiles.push(Profile { name, cfg: Config::default() });
        store.active = store.profiles.len() - 1;
    }
    if import {
        match serde_json::from_str::<Config>(ux.import_text.trim()) {
            Ok(mut cfg) => {
                cfg.normalize();
                let name = store.unique_name("Imported");
                store.profiles.push(Profile { name, cfg });
                store.active = store.profiles.len() - 1;
                ux.import_text.clear();
                h.toast("Profile imported and selected.", false);
            }
            Err(_) => h.toast("That text is not a Blitz profile.", true),
        }
    }
}
