//! Settings > Customize > Appearance: pick or make a theme, share it as a file, and choose the font.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use eframe::egui::{self, Align, Align2, Color32, FontFamily, FontId, Id, Layout, Painter, Rect, Sense, Stroke, TextureHandle, Ui};

use super::theme::*;
use super::widgets::*;
use super::{fonts, Cx};
use crate::appearance::{self, Appearance, Colors, Rgb, Source, Theme, MAX_SOURCES};

enum Msg {
    Imported(Theme),
    /// A new logo for new instances was saved.
    IconSaved,
}

/// What is chosen and what is being edited. Changes apply at once and save themselves.
pub struct Look {
    pub cfg: Appearance,
    root: PathBuf,
    /// The id of the custom theme open in the editor.
    pub editing: Option<String>,
    dirty: bool,
    pending_delete: Option<String>,
    inbox: Arc<Mutex<Vec<Msg>>>,
}

impl Look {
    pub fn new(root: PathBuf, cfg: Appearance) -> Look {
        Look { cfg, root, editing: None, dirty: false, pending_delete: None, inbox: Arc::new(Mutex::new(Vec::new())) }
    }
}

pub fn in_editor(cx: &Cx) -> bool {
    cx.st.look.editing.is_some()
}

pub fn close_editor(cx: &mut Cx) {
    cx.st.look.editing = None;
    cx.st.look.pending_delete = None;
}

fn k(c: Rgb) -> Color32 {
    Color32::from_rgb(c.0[0], c.0[1], c.0[2])
}

fn apply_active(cx: &Cx) {
    apply_theme(cx.ctx, &cx.st.look.cfg.active());
}

pub fn draw(ui: &mut Ui, cx: &mut Cx, pw: f32) {
    drain_inbox(cx);
    if cx.st.look.editing.is_some() {
        editor(ui, cx, pw);
    } else {
        main_view(ui, cx, pw);
    }
    // save once the pointer is up, so dragging a colour does not write the file on every frame
    let down = cx.ctx.input(|i| i.pointer.any_down());
    let look = &mut cx.st.look;
    if look.dirty && !down {
        look.cfg.save(&look.root);
        look.dirty = false;
    }
}

fn drain_inbox(cx: &mut Cx) {
    let msgs: Vec<Msg> = std::mem::take(&mut *cx.st.look.inbox.lock().unwrap());
    for m in msgs {
        match m {
            Msg::IconSaved => {
                cx.st.icons.reload_default_custom();
                cx.st.look.cfg.icon = appearance::ICON_CUSTOM.into();
                cx.st.look.dirty = true;
                cx.h.toast("Logo saved. New instances will use it.", false);
            }
            Msg::Imported(t) => {
                let name = t.name.clone();
                cx.st.look.cfg.theme = t.id.clone();
                cx.st.look.cfg.custom.push(t);
                cx.st.look.dirty = true;
                apply_active(cx);
                cx.h.toast(format!("Imported the theme \"{}\"", name), false);
            }
        }
    }
}

/* ------------------------------------------------------------------ */
/* Theme cards                                                         */
/* ------------------------------------------------------------------ */

fn fill_with(p: &Painter, r: Rect, grad: &Option<Vec<Source>>, base: Color32, rounding: f32) {
    match grad {
        Some(s) => paint_gradient(p, r, s, base),
        None => {
            p.rect_filled(r, rounding, base);
        }
    }
}

/// A tiny picture of the app in this theme.
fn draw_preview(p: &Painter, r: Rect, t: &Theme) {
    let c = &t.colors;
    fill_with(p, r, &t.background_gradient, k(c.background), 6.0);
    let side = Rect::from_min_size(r.min, egui::vec2(r.width() * 0.28, r.height()));
    fill_with(p, side, &t.sidebar_gradient, k(c.sidebar), 6.0);
    for i in 0..3 {
        let y = side.top() + 10.0 + i as f32 * 9.0;
        let w = if i == 0 { side.width() - 14.0 } else { side.width() - 22.0 };
        p.rect_filled(Rect::from_min_size(egui::pos2(side.left() + 7.0, y), egui::vec2(w, 4.0)), 2.0, if i == 0 { k(c.primary) } else { k(c.muted) });
    }
    let x0 = side.right() + 7.0;
    let pw = r.right() - 7.0 - x0;
    let h = (r.height() - 22.0) / 2.0;
    for i in 0..2 {
        let pr = Rect::from_min_size(egui::pos2(x0, r.top() + 7.0 + i as f32 * (h + 8.0)), egui::vec2(pw, h));
        p.rect_filled(pr, 4.0, k(c.panel));
        p.rect_stroke(pr, 4.0, Stroke::new(1.0_f32, k(c.border)));
        p.rect_filled(Rect::from_min_size(pr.min + egui::vec2(5.0, 5.0), egui::vec2(pw * 0.5, 3.0)), 1.5, k(c.text));
        if i == 1 {
            p.rect_filled(Rect::from_min_size(egui::pos2(pr.left() + 5.0, pr.bottom() - 11.0), egui::vec2(26.0, 6.0)), 3.0, k(c.primary));
            p.rect_filled(Rect::from_min_size(egui::pos2(pr.left() + 36.0, pr.bottom() - 10.0), egui::vec2(20.0, 4.0)), 2.0, k(c.accent));
        } else {
            p.rect_filled(Rect::from_min_size(pr.min + egui::vec2(5.0, 12.0), egui::vec2(pw * 0.7, 3.0)), 1.5, k(c.muted));
        }
    }
}

fn card(ui: &mut Ui, t: &Theme, selected: bool, w: f32) -> bool {
    let (r, _) = ui.allocate_exact_size(egui::vec2(w, 112.0), Sense::hover());
    let resp = ui.interact(r, Id::new(("theme_card", &t.id)), Sense::click());
    let hot = resp.hovered();
    let p = ui.painter();
    p.rect_filled(r, 14.0, PANEL2());
    let pv = Rect::from_min_max(r.min + egui::vec2(8.0, 8.0), egui::pos2(r.right() - 8.0, r.bottom() - 34.0));
    draw_preview(p, pv, t);
    let name = fit(ui, &t.name, font_med(13.0), w - 24.0);
    let p = ui.painter();
    p.text(egui::pos2(r.left() + 12.0, r.bottom() - 17.0), Align2::LEFT_CENTER, name, font_med(13.0), TEXT());
    let stroke = if selected { Stroke::new(2.0_f32, VIOLET()) } else if hot { Stroke::new(1.0_f32, line_hot()) } else { Stroke::new(1.0_f32, LINE()) };
    p.rect_stroke(r, 14.0, stroke);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}

enum Act {
    Pick(String),
    Create,
    Import,
    Export,
    Edit(String),
    Delete(String),
    Font(String),
    Icon(&'static str),
    UploadIcon,
}

fn main_view(ui: &mut Ui, cx: &mut Cx, pw: f32) {
    let themes = cx.st.look.cfg.all();
    let cur = cx.st.look.cfg.theme.clone();
    let cur_theme = cx.st.look.cfg.active();
    let font = cx.st.look.cfg.font.clone();
    let mut act: Option<Act> = None;

    panel(ui, pw, false, |ui| {
        panel_title(ui, "Theme", false);
        hint(ui, "Pick a look for the whole app, or make your own. Changes apply right away and are saved for you.");
        ui.horizontal(|ui| {
            if btn(ui, "Create your own", Kind::Primary, true, egui::vec2(170.0, 40.0)).clicked() {
                act = Some(Act::Create);
            }
            if btn(ui, "Import a theme", Kind::Ghost, true, egui::vec2(160.0, 40.0)).clicked() {
                act = Some(Act::Import);
            }
        });
        let inner = pw - 42.0;
        let gap = 10.0;
        let cols = (((inner + gap) / (150.0 + gap)) as usize).clamp(2, 5);
        let cw = (inner - gap * (cols - 1) as f32) / cols as f32;
        for chunk in themes.chunks(cols) {
            ui.horizontal(|ui| {
                for t in chunk {
                    if card(ui, t, t.id == cur, cw) {
                        act = Some(Act::Pick(t.id.clone()));
                    }
                }
            });
        }
        ui.add_space(2.0);
        ui.horizontal(|ui| {
            ui.label(med(format!("Using: {}", cur_theme.name), 14.0));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if !cur_theme.is_builtin() && btn_small(ui, "Delete", Kind::Danger, true, egui::vec2(84.0, 30.0)).clicked() {
                    act = Some(Act::Delete(cur_theme.id.clone()));
                }
                if btn_small(ui, "Export", Kind::Ghost, true, egui::vec2(84.0, 30.0)).clicked() {
                    act = Some(Act::Export);
                }
                let label = if cur_theme.is_builtin() { "Customize a copy" } else { "Edit" };
                if btn_small(ui, label, Kind::Ghost, true, egui::vec2(if cur_theme.is_builtin() { 150.0 } else { 84.0 }, 30.0)).clicked() {
                    act = Some(Act::Edit(cur_theme.id.clone()));
                }
            });
        });
    });

    ui.add_space(8.0);
    let icon_sel = cx.st.look.cfg.icon.clone();
    let block_tex = cx.st.icons.block();
    let blitz_tex = cx.st.icons.blitz();
    let custom_tex = cx.st.icons.default_custom(cx.ctx, &appearance::custom_icon_path(&cx.st.look.root));
    panel(ui, pw, false, |ui| {
        panel_title(ui, "Logo for new instances", false);
        hint(ui, "Every new instance you make starts with this logo on its card. Instances you already have keep theirs.");
        let tw = ((pw - 42.0 - 20.0) / 3.0).min(170.0);
        ui.horizontal(|ui| {
            if logo_tile(ui, Some(&block_tex), "Minecraft block", icon_sel == appearance::ICON_BLOCK, tw) {
                act = Some(Act::Icon(appearance::ICON_BLOCK));
            }
            if logo_tile(ui, Some(&blitz_tex), "Blitz logo", icon_sel == appearance::ICON_BLITZ, tw) {
                act = Some(Act::Icon(appearance::ICON_BLITZ));
            }
            let label = if custom_tex.is_some() { "Your logo" } else { "Your own" };
            if logo_tile(ui, custom_tex.as_ref(), label, icon_sel == appearance::ICON_CUSTOM && custom_tex.is_some(), tw) {
                act = Some(if custom_tex.is_some() { Act::Icon(appearance::ICON_CUSTOM) } else { Act::UploadIcon });
            }
        });
        let label = if custom_tex.is_some() { "Upload a different logo" } else { "Upload your own logo" };
        if btn(ui, label, Kind::Ghost, true, egui::vec2(230.0, 40.0)).clicked() {
            act = Some(Act::UploadIcon);
        }
        hint(ui, "PNG, JPG, WebP or GIF. It is cut to a square.");
    });

    ui.add_space(8.0);
    panel(ui, pw, false, |ui| {
        panel_title(ui, "Font", false);
        hint(ui, "The typeface used everywhere in Blitz. Each name is shown in its own font.");
        let w = ui.available_width();
        let cur = fonts::find(&font);
        let (cur_name, cur_kind, cur_family) = match cur {
            Some(c) => (c.name, c.kind, fonts::preview_family(c.id)),
            None => ("Default", "Poppins", fonts::preview_family(fonts::DEFAULT_ID)),
        };
        // the closed box shows the font in use; clicking it opens the list
        let (box_r, box_resp) = ui.allocate_exact_size(egui::vec2(w, 46.0), Sense::click());
        let pop_id = Id::new("font-popup");
        {
            let open = ui.memory(|m| m.is_popup_open(pop_id));
            let hot = box_resp.hovered() || open;
            let p = ui.painter();
            p.rect_filled(box_r, 12.0, FIELD_BG());
            p.rect_stroke(box_r, 12.0, Stroke::new(1.0_f32, if open { VIOLET() } else if hot { line_hot() } else { LINE() }));
            p.text(egui::pos2(box_r.left() + 16.0, box_r.center().y), Align2::LEFT_CENTER, cur_name, FontId::new(18.0, cur_family), TEXT());
            p.text(egui::pos2(box_r.right() - 44.0, box_r.center().y), Align2::RIGHT_CENTER, cur_kind, font_reg(12.0), MUTED());
            let c = egui::pos2(box_r.right() - 20.0, box_r.center().y);
            let d = if open { -1.0 } else { 1.0 };
            let st = Stroke::new(1.8_f32, if hot { TEXT() } else { MUTED() });
            p.line_segment([c + egui::vec2(-5.0, -2.5 * d), c + egui::vec2(0.0, 2.5 * d)], st);
            p.line_segment([c + egui::vec2(0.0, 2.5 * d), c + egui::vec2(5.0, -2.5 * d)], st);
        }
        if box_resp.clone().on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
            ui.memory_mut(|m| m.toggle_popup(pop_id));
        }
        let room_below = ui.ctx().screen_rect().bottom() - box_r.bottom();
        let side = if room_below < 300.0 && box_r.top() > room_below { egui::AboveOrBelow::Above } else { egui::AboveOrBelow::Below };
        let list_h = (if side == egui::AboveOrBelow::Above { box_r.top() } else { room_below } - 40.0).clamp(160.0, 440.0);
        egui::popup::popup_above_or_below_widget(ui, pop_id, &box_resp, side, egui::PopupCloseBehavior::CloseOnClickOutside, |ui| {
            ui.set_min_width(w);
            egui::ScrollArea::vertical().max_height(list_h).show(ui, |ui| {
                let rw = ui.available_width();
                ui.spacing_mut().item_spacing.y = 2.0;
                if font_row(ui, rw, "Default", "Poppins", fonts::preview_family(fonts::DEFAULT_ID), cur.is_none()) {
                    act = Some(Act::Font(fonts::DEFAULT_ID.into()));
                }
                let mc = &fonts::MINECRAFT;
                if font_row(ui, rw, mc.name, mc.kind, fonts::preview_family(mc.id), font == mc.id) {
                    act = Some(Act::Font(mc.id.into()));
                }
                // the dividing line between the two special fonts and all the others
                ui.add_space(6.0);
                let (line, _) = ui.allocate_exact_size(egui::vec2(rw, 1.0), Sense::hover());
                ui.painter().rect_filled(line, 0.0, LINE());
                ui.add_space(6.0);
                for c in fonts::MORE.iter() {
                    if font_row(ui, rw, c.name, c.kind, fonts::preview_family(c.id), font == c.id) {
                        act = Some(Act::Font(c.id.into()));
                    }
                }
            });
            if act.is_some() {
                ui.memory_mut(|m| m.close_popup());
            }
        });
    });

    let Some(a) = act else { return };
    match a {
        Act::Pick(id) => {
            cx.st.look.cfg.theme = id;
            cx.st.look.dirty = true;
            apply_active(cx);
        }
        Act::Create => {
            let base = cx.st.look.cfg.active();
            create_from(cx, base);
        }
        Act::Edit(id) => {
            if let Some(t) = cx.st.look.cfg.custom.iter().find(|t| t.id == id) {
                let _ = t;
                cx.st.look.cfg.theme = id.clone();
                cx.st.look.editing = Some(id);
                apply_active(cx);
            } else {
                // a built-in theme is never changed: work on a copy
                let base = cx.st.look.cfg.active();
                create_from(cx, base);
            }
        }
        Act::Delete(id) => delete_theme(cx, &id),
        Act::Import => {
            let inbox = cx.st.look.inbox.clone();
            cx.h.spawn(move |h| {
                let pick = rfd::FileDialog::new().set_title("Import a Blitz theme").add_filter("Blitz theme", &["json", "blitztheme"]).pick_file();
                if let Some(path) = pick {
                    match appearance::read_file(&path) {
                        Ok(t) => inbox.lock().unwrap().push(Msg::Imported(t)),
                        Err(e) => h.toast(e, true),
                    }
                }
                h.repaint();
            });
        }
        Act::Export => export(cx, cur_theme),
        Act::Icon(id) => {
            cx.st.look.cfg.icon = id.into();
            cx.st.look.dirty = true;
        }
        Act::UploadIcon => {
            let inbox = cx.st.look.inbox.clone();
            let root = cx.st.look.root.clone();
            cx.h.spawn(move |h| {
                let pick = rfd::FileDialog::new().set_title("Choose a logo").add_filter("Pictures", &["png", "jpg", "jpeg", "webp", "gif"]).pick_file();
                if let Some(path) = pick {
                    match std::fs::read(&path).map_err(|e| format!("Could not open the file: {}", e)).and_then(|b| appearance::save_custom_icon(&root, &b)) {
                        Ok(()) => inbox.lock().unwrap().push(Msg::IconSaved),
                        Err(e) => h.toast(e, true),
                    }
                }
                h.repaint();
            });
        }
        Act::Font(id) => {
            cx.st.look.cfg.font = id.clone();
            cx.st.look.dirty = true;
            apply_font(cx.ctx, &id);
        }
    }
}

fn logo_tile(ui: &mut Ui, tex: Option<&TextureHandle>, label: &str, selected: bool, w: f32) -> bool {
    let (r, _) = ui.allocate_exact_size(egui::vec2(w, 118.0), Sense::hover());
    let resp = ui.interact(r, Id::new(("logo_tile", label)), Sense::click());
    let p = ui.painter();
    p.rect_filled(r, 14.0, PANEL2());
    let img = Rect::from_center_size(egui::pos2(r.center().x, r.top() + 44.0), egui::vec2(64.0, 64.0));
    match tex {
        Some(t) => {
            p.image(t.id(), img, uv_full(), Color32::WHITE);
        }
        None => {
            p.rect_stroke(img.shrink(6.0), 10.0, Stroke::new(1.5_f32, MUTED()));
            let c = img.center();
            p.line_segment([c + egui::vec2(-9.0, 0.0), c + egui::vec2(9.0, 0.0)], Stroke::new(2.0_f32, MUTED()));
            p.line_segment([c + egui::vec2(0.0, -9.0), c + egui::vec2(0.0, 9.0)], Stroke::new(2.0_f32, MUTED()));
        }
    }
    p.text(egui::pos2(r.center().x, r.bottom() - 18.0), Align2::CENTER_CENTER, label, font_med(13.0), TEXT());
    let stroke = if selected { Stroke::new(2.0_f32, VIOLET()) } else if resp.hovered() { Stroke::new(1.0_f32, line_hot()) } else { Stroke::new(1.0_f32, LINE()) };
    p.rect_stroke(r, 14.0, stroke);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}

fn font_row(ui: &mut Ui, w: f32, name: &str, kind: &str, family: FontFamily, selected: bool) -> bool {
    let (r, _) = ui.allocate_exact_size(egui::vec2(w, 40.0), Sense::hover());
    let resp = ui.interact(r, Id::new(("font_row", name)), Sense::click());
    let p = ui.painter();
    if selected {
        p.rect_filled(r, 10.0, alpha(VIOLET(), 0.16));
    } else if resp.hovered() {
        p.rect_filled(r, 10.0, overlay(0.06));
    }
    p.text(egui::pos2(r.left() + 14.0, r.center().y), Align2::LEFT_CENTER, name, FontId::new(17.0, family), TEXT());
    p.text(egui::pos2(r.right() - 40.0, r.center().y), Align2::RIGHT_CENTER, kind, font_reg(12.0), MUTED());
    if selected {
        let c = egui::pos2(r.right() - 20.0, r.center().y);
        let st = Stroke::new(2.0_f32, ACCENT());
        p.line_segment([c + egui::vec2(-5.0, 0.5), c + egui::vec2(-1.5, 4.0)], st);
        p.line_segment([c + egui::vec2(-1.5, 4.0), c + egui::vec2(5.5, -4.0)], st);
    }
    resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}

fn create_from(cx: &mut Cx, mut base: Theme) {
    let mut name = if base.is_builtin() { format!("{} copy", base.name) } else { format!("{} 2", base.name) };
    name.truncate(40);
    base.name = name;
    base.id = appearance::new_custom_id();
    let id = base.id.clone();
    cx.st.look.cfg.custom.push(base);
    cx.st.look.cfg.theme = id.clone();
    cx.st.look.editing = Some(id);
    cx.st.look.dirty = true;
    apply_active(cx);
}

fn delete_theme(cx: &mut Cx, id: &str) {
    let look = &mut cx.st.look;
    look.cfg.custom.retain(|t| t.id != id);
    if look.cfg.theme == id {
        look.cfg.theme = "blitz".into();
    }
    look.editing = None;
    look.pending_delete = None;
    look.dirty = true;
    apply_active(cx);
}

fn export(cx: &mut Cx, t: Theme) {
    let file: String = t.name.chars().map(|c| if c.is_alphanumeric() { c } else { '-' }).collect();
    cx.h.spawn(move |h| {
        let pick = rfd::FileDialog::new()
            .set_title("Save this theme")
            .set_file_name(format!("{}.json", file.trim_matches('-')))
            .add_filter("Blitz theme", &["json"])
            .save_file();
        if let Some(path) = pick {
            match appearance::write_file(&path, &t) {
                Ok(()) => h.toast(format!("Saved \"{}\". Anyone can import it in Blitz.", t.name), false),
                Err(e) => h.toast(e, true),
            }
        }
        h.repaint();
    });
}

/* ------------------------------------------------------------------ */
/* Editor                                                              */
/* ------------------------------------------------------------------ */

fn groups(c: &mut Colors) -> Vec<(&'static str, Vec<(&'static str, &'static str, &mut Rgb)>)> {
    let Colors { background, sidebar, panel, panel_alt, input, border, dialog_border, text, muted, on_primary, primary, accent, blue, red, green, amber, danger, overlay } = c;
    vec![
        (
            "Surfaces",
            vec![
                ("Background", "The page behind everything", background),
                ("Sidebar", "The menu down the left side", sidebar),
                ("Panels", "Cards and boxes", panel),
                ("Raised surfaces", "Hovered rows, menus and chips", panel_alt),
                ("Inputs", "Text boxes and dark inset areas", input),
                ("Borders", "Lines around panels", border),
                ("Dialog borders", "Lines around pop-up windows", dialog_border),
                ("Hover tint", "Laid over things the pointer is on (white on dark themes, black on light)", overlay),
            ],
        ),
        (
            "Text",
            vec![
                ("Text", "Titles and normal text", text),
                ("Muted text", "Hints and small print", muted),
                ("Text on buttons", "Writing on top of the main colour", on_primary),
            ],
        ),
        (
            "Colours",
            vec![
                ("Main colour", "Buttons, switches and highlights", primary),
                ("Accent", "Names, links and small highlights", accent),
                ("Blue", "The blue end of the logo line", blue),
                ("Red", "The red end of the logo line", red),
            ],
        ),
        (
            "Status",
            vec![
                ("Success", "Things that went well", green),
                ("Warning", "Things to watch out for", amber),
                ("Danger", "Errors and delete buttons", danger),
            ],
        ),
    ]
}

fn color_row(ui: &mut Ui, name: &str, desc: &str, c: &mut Rgb) {
    ui.horizontal(|ui| {
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            ui.label(med(name, 14.0));
            ui.label(reg(desc, 12.0).color(MUTED()));
        });
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            egui::color_picker::color_edit_button_srgb(ui, &mut c.0);
            ui.label(mono(c.to_hex(), 12.5).color(MUTED()));
        });
    });
}

/// A round dial for an angle: drag the dot, 0 is the top and it turns clockwise.
fn dial(ui: &mut Ui, angle: &mut f32) {
    let (r, resp) = ui.allocate_exact_size(egui::vec2(44.0, 44.0), Sense::click_and_drag());
    if resp.dragged() || resp.clicked() {
        if let Some(pos) = resp.interact_pointer_pos() {
            let v = pos - r.center();
            if v.length() > 3.0 {
                *angle = v.x.atan2(-v.y).to_degrees().rem_euclid(360.0).round() % 360.0;
            }
        }
    }
    let p = ui.painter();
    let c = r.center();
    p.circle_filled(c, 20.0, FIELD_BG());
    p.circle_stroke(c, 20.0, Stroke::new(1.0_f32, if resp.hovered() { line_hot() } else { LINE() }));
    p.line_segment([c + egui::vec2(0.0, -20.0), c + egui::vec2(0.0, -16.0)], Stroke::new(1.5_f32, MUTED()));
    let a = angle.to_radians();
    let tip = c + egui::vec2(a.sin(), -a.cos()) * 14.0;
    p.line_segment([c, tip], Stroke::new(2.0_f32, ACCENT()));
    p.circle_filled(tip, 4.5, VIOLET());
    resp.on_hover_cursor(egui::CursorIcon::Grab).on_hover_text("Drag to choose the side this colour comes from");
}

fn gradient_editor(ui: &mut Ui, title: &str, grad: &mut Option<Vec<Source>>, base: Rgb, primary: Rgb, w: f32) {
    ui.label(med(title, 14.5));
    let mut on = grad.is_some();
    if ui.checkbox(&mut on, reg("Use a gradient instead of one colour", 13.5)).changed() {
        *grad = if on {
            let mix = |a: Rgb, b: Rgb| Rgb([0, 1, 2].map(|i| ((a.0[i] as f32 * 0.55) + (b.0[i] as f32 * 0.45)) as u8));
            Some(vec![Source { color: mix(base, primary), angle: 0.0, strength: 1.0 }, Source { color: base, angle: 180.0, strength: 1.0 }])
        } else {
            None
        };
    }
    let Some(list) = grad else { return };
    let (r, _) = ui.allocate_exact_size(egui::vec2(w, 100.0), Sense::hover());
    paint_gradient(ui.painter(), r, list, k(base));
    ui.painter().rect_stroke(r, 0.0, Stroke::new(1.0_f32, LINE()));
    hint(ui, "Each colour comes from the side its angle points to: 0° is the top, 90° the right, 180° the bottom, 270° the left. Strength is how far it reaches.");
    let mut remove: Option<usize> = None;
    let many = list.len() > 1;
    for (i, s) in list.iter_mut().enumerate() {
        ui.push_id(i, |ui| {
            ui.horizontal(|ui| {
                dial(ui, &mut s.angle);
                egui::color_picker::color_edit_button_srgb(ui, &mut s.color.0);
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 4.0;
                    ui.horizontal(|ui| {
                        ui.label(reg("Angle", 12.5).color(MUTED()));
                        ui.add(egui::DragValue::new(&mut s.angle).range(0.0..=360.0).speed(1.0).suffix("°"));
                        ui.label(reg("Strength", 12.5).color(MUTED()));
                        ui.add(egui::DragValue::new(&mut s.strength).range(0.2..=6.0).speed(0.02).max_decimals(2));
                    });
                });
                if many && btn_small(ui, "Remove", Kind::Ghost, true, egui::vec2(80.0, 28.0)).clicked() {
                    remove = Some(i);
                }
            });
        });
    }
    if let Some(i) = remove {
        list.remove(i);
    }
    if list.len() < MAX_SOURCES && btn_small(ui, "Add a colour", Kind::Ghost, true, egui::vec2(130.0, 30.0)).clicked() {
        let angle = list.last().map(|s| (s.angle + 90.0) % 360.0).unwrap_or(0.0);
        list.push(Source { color: primary, angle, strength: 1.0 });
    }
}

fn editor(ui: &mut Ui, cx: &mut Cx, pw: f32) {
    let Some(id) = cx.st.look.editing.clone() else { return };
    let Some(mut t) = cx.st.look.cfg.custom.iter().find(|t| t.id == id).cloned() else {
        cx.st.look.editing = None;
        return;
    };
    let before = t.clone();
    let mut export_it = false;
    let mut delete_it = false;
    let inner = pw - 42.0;

    panel(ui, pw, false, |ui| {
        panel_title(ui, "Name", false);
        field(ui, &mut t.name, "My theme", inner);
        t.name.truncate(40);
        hint(ui, "This is the live theme: everything you change shows up in the app straight away.");
    });
    for (title, rows) in groups(&mut t.colors) {
        ui.add_space(8.0);
        panel(ui, pw, false, |ui| {
            panel_title(ui, title, false);
            for (name, desc, c) in rows {
                color_row(ui, name, desc, c);
            }
        });
    }
    ui.add_space(8.0);
    panel(ui, pw, false, |ui| {
        egui::CollapsingHeader::new(bold("Advanced: gradients", 16.0)).default_open(t.background_gradient.is_some() || t.sidebar_gradient.is_some()).show(ui, |ui| {
            let (bg, side, primary) = (t.colors.background, t.colors.sidebar, t.colors.primary);
            gradient_editor(ui, "Page background", &mut t.background_gradient, bg, primary, inner);
            ui.add_space(10.0);
            gradient_editor(ui, "Sidebar", &mut t.sidebar_gradient, side, primary, inner);
        });
    });
    ui.add_space(8.0);
    panel(ui, pw, false, |ui| {
        panel_title(ui, "Share", false);
        hint(ui, "Save this theme as a file to send to friends. They can add it with Import a theme.");
        ui.horizontal(|ui| {
            if btn(ui, "Export this theme", Kind::Ghost, true, egui::vec2(190.0, 40.0)).clicked() {
                export_it = true;
            }
            let armed = cx.st.look.pending_delete.as_deref() == Some(id.as_str());
            let label = if armed { "Click again to delete" } else { "Delete this theme" };
            if btn(ui, label, Kind::Danger, true, egui::vec2(200.0, 40.0)).clicked() {
                if armed {
                    delete_it = true;
                } else {
                    cx.st.look.pending_delete = Some(id.clone());
                }
            }
        });
    });

    if delete_it {
        delete_theme(cx, &id);
        return;
    }
    if export_it {
        export(cx, t.clone());
    }
    if t != before {
        if let Some(slot) = cx.st.look.cfg.custom_mut(&id) {
            *slot = t;
        }
        cx.st.look.dirty = true;
        if cx.st.look.cfg.theme == id {
            apply_active(cx);
        }
    }
}
