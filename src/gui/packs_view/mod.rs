//! Texture Packs: create packs, pick any vanilla texture, paint it, and use the pack in a game.
//!
//! Screens: the pack list, then one workspace per pack with the texture browser on the left and
//! the painting studio on the right.
//!
//! - `doc.rs`     the pixel document (undo, brushes, shapes, frames), no UI, unit tested
//! - `studio.rs`  the editor UI: tools, canvas, colours, animation timeline
//! - `browser.rs` the texture browser
//! - `paint.rs`   small drawing helpers

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use eframe::egui::{self, vec2, Align, Frame, Key, Layout, Margin, Sense, Stroke, Ui};

mod browser;
mod doc;
mod paint;
mod studio;

use super::dialogs::dialog;
use super::images::decode_image;
use super::theme::*;
use super::widgets::*;
use super::Cx;
use crate::packs::{self, PackInfo, FORMATS};
use doc::{split_frames, Doc};
use paint::*;
use studio::{Out, Studio};

#[derive(Clone, Copy, PartialEq)]
enum Leave {
    /// Close the open texture.
    Texture,
    /// Go back to the list of packs.
    AllPacks,
}

#[derive(Clone, Copy, PartialEq)]
enum Dialog {
    None,
    New,
    Settings,
    Delete,
    Unsaved(Leave),
}

#[derive(Clone, Copy)]
enum Pick {
    Icon,
    Picture,
    Export,
}

/// The tabs at the top of the Texture Packs page.
#[derive(Clone, Copy, PartialEq)]
pub enum PackTab {
    /// The packs you paint yourself.
    Custom,
    /// Texture packs from Modrinth and CurseForge.
    Browse,
    /// What is installed in an instance.
    Installed,
}

pub struct PacksState {
    pub tab: PackTab,
    loaded: bool,
    packs: Vec<PackInfo>,
    sel: Option<String>,
    dialog: Dialog,
    new_name: String,
    new_desc: String,
    new_ver: usize,
    new_res: u32,
    edit_name: String,
    edit_desc: String,
    inst_sel: usize,
    show_browser: bool,
    thumbs: Thumbs,
    br: browser::Browser,
    studio: Option<Studio>,
    pick: Arc<Mutex<Option<(Pick, PathBuf)>>>,
}

impl PacksState {
    /// Whether the page is showing the Browse or Installed tab (no pack open in the studio).
    pub fn on_browser_tab(&self) -> bool {
        self.sel.is_none() && self.tab != PackTab::Custom
    }

    pub fn new() -> PacksState {
        PacksState {
            tab: PackTab::Custom,
            loaded: false,
            packs: Vec::new(),
            sel: None,
            dialog: Dialog::None,
            new_name: String::new(),
            new_desc: String::new(),
            new_ver: 0,
            new_res: 16,
            edit_name: String::new(),
            edit_desc: String::new(),
            inst_sel: 0,
            show_browser: true,
            thumbs: Thumbs::default(),
            br: browser::Browser::new(),
            studio: None,
            pick: Arc::new(Mutex::new(None)),
        }
    }

    fn unsaved(&self) -> bool {
        self.studio.as_ref().map(|s| s.unsaved()).unwrap_or(false)
    }

    /// Called when "Texture Packs" is clicked in the sidebar. Coming from another page keeps
    /// the open pack and texture; clicking it again on this page goes back to the list.
    pub fn reset_view(&mut self, home: bool) {
        self.loaded = false;
        if !home {
            return;
        }
        if self.unsaved() {
            self.dialog = Dialog::Unsaved(Leave::AllPacks);
        } else {
            self.sel = None;
            self.studio = None;
            self.dialog = Dialog::None;
        }
    }
}

/* ------------------------------------------------------------------ */
/* Helpers                                                              */
/* ------------------------------------------------------------------ */

fn refresh(cx: &mut Cx) {
    let app = &cx.h.app;
    let ps = &mut cx.st.packs;
    ps.packs = app.list_packs();
    if let Some(id) = ps.sel.clone() {
        if ps.packs.iter().any(|p| p.id == id) {
            ps.br.mine = app.list_pack_textures(&id);
        } else {
            ps.sel = None;
            ps.studio = None;
        }
    }
    ps.loaded = true;
}

fn pick_file(cx: &Cx, kind: Pick, title: &'static str, save_name: Option<String>) {
    let slot = cx.st.packs.pick.clone();
    cx.h.spawn(move |h| {
        let res = match save_name {
            Some(n) => rfd::FileDialog::new().set_title(title).set_file_name(&n).add_filter("Zip", &["zip"]).save_file(),
            None => rfd::FileDialog::new().set_title(title).add_filter("Picture", &["png", "jpg", "jpeg", "webp", "gif"]).pick_file(),
        };
        if let Some(p) = res {
            *slot.lock().unwrap() = Some((kind, p));
        }
        h.repaint();
    });
}

fn handle_pick(cx: &mut Cx, kind: Pick, path: PathBuf) {
    let h = cx.h;
    let Some(id) = cx.st.packs.sel.clone() else { return };
    match kind {
        Pick::Icon => match h.app.set_pack_icon(&id, &path) {
            Ok(()) => {
                cx.st.packs.thumbs.forget(&format!("icon:{}", id));
                h.toast("Pack icon updated.", false);
            }
            Err(e) => h.toast(e.to_string(), true),
        },
        Pick::Picture => {
            if let Some(st) = cx.st.packs.studio.as_mut() {
                match std::fs::read(&path).ok().and_then(|b| decode_image(&b, 0)) {
                    Some(img) => st.doc.replace_with(img.w, img.h, img.pix),
                    None => h.toast("That file is not a picture Blitz can read.", true),
                }
            }
        }
        Pick::Export => {
            let app = h.app.clone();
            h.spawn(move |h| h.report(app.export_pack_zip(&id, &path), "Pack exported."));
        }
    }
}

fn open_pack(cx: &mut Cx, id: &str) {
    let app = cx.h.app.clone();
    let ps = &mut cx.st.packs;
    let Some(pack) = ps.packs.iter().find(|p| p.id == id).cloned() else { return };
    ps.sel = Some(id.to_string());
    ps.studio = None;
    ps.dialog = Dialog::None;
    ps.show_browser = true;
    ps.thumbs.forget_textures();
    ps.br.open(&pack, app.list_pack_textures(id));
    ps.edit_name = pack.name.clone();
    ps.edit_desc = pack.description.clone();
}

fn leave_pack(cx: &mut Cx) {
    cx.st.packs.sel = None;
    cx.st.packs.studio = None;
    refresh(cx);
}

/// Write the open texture into the pack. Returns false if saving failed.
fn save_studio(cx: &mut Cx, pack_id: &str) -> bool {
    let h = cx.h;
    let (rel, w, strip_h, strip, anim) = match cx.st.packs.studio.as_ref() {
        Some(s) => (s.rel.clone(), s.doc.w as u32, s.doc.strip_height() as u32, s.doc.strip(), s.doc.anim_params()),
        None => return true,
    };
    match h.app.write_pack_texture(pack_id, &rel, w, strip_h, strip, anim) {
        Ok(()) => {
            let ps = &mut cx.st.packs;
            if let Some(s) = ps.studio.as_mut() {
                s.doc.mark_saved();
            }
            ps.thumbs.forget(&format!("m:{}:{}", pack_id, rel));
            ps.br.mine = h.app.list_pack_textures(pack_id);
            h.toast("Saved to your pack.", false);
            true
        }
        Err(e) => {
            h.toast(e.to_string(), true);
            false
        }
    }
}

/// Open a texture in the studio, from the pack if it is already there, else from Minecraft.
fn open_texture(cx: &mut Cx, pack: &PackInfo, rel: &str, narrow: bool) {
    let h = cx.h;
    if cx.st.packs.unsaved() && !save_studio(cx, &pack.id) {
        return;
    }
    let ps = &mut cx.st.packs;
    let mine = h.app.read_pack_texture(&pack.id, rel);
    let from_pack = mine.is_some();
    let bytes = mine.or_else(|| ps.br.vanilla.as_mut().and_then(|v| packs::read_vanilla(&mut v.1, rel)));
    let Some(img) = bytes.and_then(|b| decode_image(&b, 0)) else {
        h.toast("Could not open that texture.", true);
        return;
    };
    let meta = if from_pack {
        h.app.read_pack_meta(&pack.id, rel)
    } else {
        ps.br.vanilla.as_mut().and_then(|v| packs::read_vanilla_meta(&mut v.1, rel))
    };
    let anim = meta.as_deref().and_then(packs::parse_anim);

    // an animated texture is a stack of frames as wide as the picture (square unless the file says otherwise)
    let frame_h = anim
        .as_ref()
        .and_then(|a| a.size)
        .filter(|(fw, fh)| *fw as usize == img.w && *fh > 0)
        .map(|(_, fh)| fh as usize)
        .unwrap_or(img.w);
    let split = anim.as_ref().and_then(|a| split_frames(img.w, img.h, frame_h, &img.pix, &a.order, &a.times));
    let (w, hh, frames, times) = match split {
        Some((f, t)) => (img.w, frame_h, f, t),
        None => (img.w, img.h, vec![img.pix.clone()], vec![0]),
    };
    let (frametime, interpolate) = anim.map(|a| (a.frametime, a.interpolate)).unwrap_or((2, false));
    let mut doc = Doc::new(w, hh, frames, frametime, interpolate).with_times(times);
    // start at the pack's resolution so there is room for detail
    let res = pack.res as usize;
    if !from_pack && doc.w < res {
        doc.resize(res);
    }
    doc.rebase();
    ps.studio = Some(Studio::new(rel.to_string(), doc));
    if narrow {
        ps.show_browser = false;
    }
}

/* ------------------------------------------------------------------ */
/* Page entry                                                           */
/* ------------------------------------------------------------------ */

pub fn draw_packs(ui: &mut Ui, cx: &mut Cx, icons: &crate::gui::images::ImageCache) {
    if !cx.st.packs.loaded {
        refresh(cx);
    }
    let picked = cx.st.packs.pick.lock().unwrap().take();
    if let Some((kind, path)) = picked {
        handle_pick(cx, kind, path);
    }
    let pack = cx.st.packs.sel.as_ref().and_then(|id| cx.st.packs.packs.iter().find(|p| p.id == *id)).cloned();
    match pack {
        Some(p) => draw_workspace(ui, cx, &p),
        None => {
            cx.st.packs.sel = None;
            cx.st.packs.studio = None;
            draw_list(ui, cx, icons);
        }
    }
    draw_dialogs(cx);
}

/* ------------------------------------------------------------------ */
/* Pack list                                                            */
/* ------------------------------------------------------------------ */

fn draw_list(ui: &mut Ui, cx: &mut Cx, icons: &crate::gui::images::ImageCache) {
    let mut open: Option<String> = None;
    let mut create = false;
    egui::ScrollArea::vertical().id_salt("pk-list").auto_shrink([false, false]).show(ui, |ui| {
        centered(ui, 1040.0, |ui, w| {
            page_header(ui, "Texture Packs", "Change how Minecraft looks. Start from any vanilla texture, paint it, and use it in your game.");
            tab_bar(ui, &mut cx.st.packs.tab);
            ui.add_space(6.0);
            match cx.st.packs.tab {
                PackTab::Custom => {}
                PackTab::Browse => {
                    crate::gui::mods_view::draw_pack_tab(ui, cx, icons, false);
                    return;
                }
                PackTab::Installed => {
                    crate::gui::mods_view::draw_pack_tab(ui, cx, icons, true);
                    return;
                }
            }
            if cx.st.packs.packs.is_empty() {
                welcome_card(ui, &mut create);
                return;
            }
            let packs = cx.st.packs.packs.clone();
            let mut budget = 6usize;
            let (_, used) = grid_width(w, 320.0, 14.0);
            centered(ui, used + 2.0, |ui, _| {
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = vec2(14.0, 14.0);
                    // the "new pack" card comes first
                    let (rect, resp) = ui.allocate_exact_size(vec2(320.0, 112.0), Sense::click());
                    let hov = resp.hovered();
                    ui.painter().rect_filled(rect, 16.0, alpha(VIOLET(), if hov { 0.16 } else { 0.07 }));
                    ui.painter().rect_stroke(rect, 16.0, Stroke::new(1.5_f32, if hov { ACCENT() } else { DIALOG_LINE() }));
                    ui.painter().text(rect.center() - vec2(0.0, 12.0), egui::Align2::CENTER_CENTER, "+", font_bold(34.0), ACCENT());
                    ui.painter().text(rect.center() + vec2(0.0, 24.0), egui::Align2::CENTER_CENTER, "New texture pack", font_med(14.0), TEXT());
                    if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                        create = true;
                    }
                    for p in packs.iter() {
                        let (rect, resp) = ui.allocate_exact_size(vec2(320.0, 112.0), Sense::click());
                        let hov = resp.hovered();
                        ui.painter().rect_filled(rect, 16.0, if hov { PANEL2() } else { PANEL() });
                        ui.painter().rect_stroke(rect, 16.0, Stroke::new(1.0_f32, if hov { line_hot() } else { LINE() }));
                        let icon = egui::Rect::from_min_size(rect.min + vec2(16.0, 16.0), vec2(80.0, 80.0));
                        let key = format!("icon:{}", p.id);
                        let app = &cx.h.app;
                        let tex = cx.st.packs.thumbs.get(cx.ctx, &key, &mut budget, || app.pack_icon_bytes(&p.id));
                        pack_icon(ui.painter(), icon, tex.as_ref(), &p.name);
                        let tx = rect.left() + 112.0;
                        let tw = rect.right() - 16.0 - tx;
                        let name = fit(ui, &p.name, font_bold(16.0), tw);
                        let name = ui.fonts(|f| f.layout_no_wrap(name, font_bold(16.0), TEXT()));
                        let desc = if p.description.trim().is_empty() { "No description" } else { p.description.trim() };
                        // up to two lines, ending in "…" when there is more
                        let mut job = egui::text::LayoutJob::simple(desc.replace('\n', " "), font_reg(12.5), MUTED(), tw);
                        job.wrap.max_rows = 2;
                        let desc = ui.fonts(|f| f.layout_job(job));
                        let info = fit(ui, &format!("{} textures, {} px", p.mc, p.res), font_med(12.0), tw);
                        let info = ui.fonts(|f| f.layout_no_wrap(info, font_med(12.0), ACCENT()));
                        // the three pieces sit together, centred beside the icon
                        let (gap_name, gap_info) = (4.0, 8.0);
                        let tall = name.size().y + gap_name + desc.size().y + gap_info + info.size().y;
                        let mut y = rect.center().y - tall / 2.0;
                        for (galley, gap) in [(name, gap_name), (desc, gap_info), (info, 0.0)] {
                            let h = galley.size().y;
                            ui.painter().galley(egui::pos2(tx, y), galley, TEXT());
                            y += h + gap;
                        }
                        if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                            open = Some(p.id.clone());
                        }
                    }
                });
            });
        });
        ui.add_space(40.0);
    });
    if create {
        cx.st.packs.dialog = Dialog::New;
    }
    if let Some(id) = open {
        open_pack(cx, &id);
    }
}

/// Custom | Browse | Installed, centred under the page description.
fn tab_bar(ui: &mut Ui, cur: &mut PackTab) {
    let tabs = [(PackTab::Custom, "Custom"), (PackTab::Browse, "Browse"), (PackTab::Installed, "Installed")];
    let (w, gap) = (130.0, 8.0);
    let total = w * 3.0 + gap * 2.0;
    ui.horizontal(|ui| {
        ui.add_space(((ui.available_width() - total) / 2.0).max(0.0));
        ui.spacing_mut().item_spacing.x = gap;
        for (tab, label) in tabs {
            let on = *cur == tab;
            let (r, resp) = ui.allocate_exact_size(vec2(w, 40.0), Sense::click());
            let p = ui.painter();
            let (fill, edge, text) = if on {
                (VIOLET(), primary_edge(), ON_PRIMARY())
            } else if resp.hovered() {
                (overlay(0.09), line_hot(), TEXT())
            } else {
                (overlay(0.04), LINE(), MUTED())
            };
            p.rect_filled(r, 14.0, fill);
            p.rect_stroke(r, 14.0, Stroke::new(1.0_f32, edge));
            p.text(r.center(), egui::Align2::CENTER_CENTER, label, font_bold(14.0), text);
            if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                *cur = tab;
            }
        }
    });
}

fn welcome_card(ui: &mut Ui, create: &mut bool) {
    centered(ui, 640.0, |ui, pw| {
        panel(ui, pw, false, |ui| {
            panel_title(ui, "Make your first texture pack", false);
            ui.add_space(4.0);
            for (n, t) in [
                ("1", "Create a pack and choose which Minecraft textures to start from. It works in every version."),
                ("2", "Pick any block, item or mob texture and paint over it."),
                ("3", "Press “Use in game” and your pack is switched on."),
            ] {
                ui.horizontal(|ui| {
                    ui.label(bold(n, 16.0).color(ACCENT()));
                    ui.label(reg(t, 14.0));
                });
            }
            ui.add_space(8.0);
            if btn(ui, "Create a pack", Kind::Primary, true, vec2(170.0, 42.0)).clicked() {
                *create = true;
            }
        });
    });
}

/* ------------------------------------------------------------------ */
/* One pack: top bar, browser, studio                                   */
/* ------------------------------------------------------------------ */

#[derive(Default)]
struct Top {
    back: bool,
    settings: bool,
    export: bool,
    folder: bool,
    icon: bool,
    use_in: Option<String>,
}

fn top_bar(ui: &mut Ui, cx: &mut Cx, pack: &PackInfo, t: &mut Top) {
    let insts: Vec<(String, String)> = cx
        .snap
        .instances
        .iter()
        .filter(|i| i.inst.loader != crate::rustclient::LOADER && !crate::bedrock::is_bedrock(&i.inst.loader))
        .map(|i| (i.inst.id.clone(), format!("{}  ·  {}", i.inst.name, i.inst.mc)))
        .collect();
    let ctx = cx.ctx;
    let app = cx.h.app.clone();
    let ps = &mut cx.st.packs;
    let mut budget = 2usize;
    let icon_tex = ps.thumbs.get(ctx, &format!("icon:{}", pack.id), &mut budget, || app.pack_icon_bytes(&pack.id));
    card(Margin::symmetric(16.0, 10.0)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            if btn_small(ui, "← All packs", Kind::Ghost, true, vec2(104.0, 36.0)).clicked() {
                t.back = true;
            }
            let (r, resp) = ui.allocate_exact_size(vec2(40.0, 40.0), Sense::click());
            pack_icon(ui.painter(), r, icon_tex.as_ref(), &pack.name);
            if resp.on_hover_text("Change the pack icon").on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                t.icon = true;
            }
            let name_w = (ui.available_width() - 520.0).max(80.0);
            let title = fit(ui, &pack.name, font_bold(17.0), name_w);
            let meta = format!("Works in every version  ·  textures from {}  ·  {} × {} px", pack.mc, pack.res, pack.res);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                ui.label(bold(title, 17.0));
                ui.label(reg(meta, 12.0).color(MUTED()));
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.menu_button("More", |ui| {
                    if ui.button("Pack settings…").clicked() {
                        t.settings = true;
                        ui.close_menu();
                    }
                    if ui.button("Export as .zip…").clicked() {
                        t.export = true;
                        ui.close_menu();
                    }
                    if ui.button("Open pack folder").clicked() {
                        t.folder = true;
                        ui.close_menu();
                    }
                });
                if insts.is_empty() {
                    ui.label(reg("Create a game in the Library to switch this pack on", 12.5).color(MUTED()));
                } else {
                    if btn(ui, "Use in game", Kind::Primary, true, vec2(120.0, 38.0)).clicked() {
                        t.use_in = Some(insts[ps.inst_sel.min(insts.len() - 1)].0.clone());
                    }
                    ps.inst_sel = ps.inst_sel.min(insts.len() - 1);
                    egui::ComboBox::from_id_salt("pk-inst")
                        .width(190.0)
                        .selected_text(reg(fit(ui, &insts[ps.inst_sel].1, font_reg(14.0), 160.0), 14.0))
                        .show_ui(ui, |ui| {
                            for (i, (_, name)) in insts.iter().enumerate() {
                                ui.selectable_value(&mut ps.inst_sel, i, name.clone());
                            }
                        });
                }
            });
        });
    });
}

fn draw_workspace(ui: &mut Ui, cx: &mut Cx, pack: &PackInfo) {
    let mut top = Top::default();
    egui::TopBottomPanel::top("pk-top")
        .frame(Frame::none().inner_margin(Margin { left: 0.0, right: 0.0, top: 0.0, bottom: 12.0 }))
        .show_separator_line(false)
        .show_inside(ui, |ui| top_bar(ui, cx, pack, &mut top));

    let w = ui.available_width();
    // side by side only when the studio still gets about 750 px
    let two = w >= 1060.0;
    let has_ed = cx.st.packs.studio.is_some();
    let show_br = !has_ed || cx.st.packs.show_browser;
    let active: Option<String> = cx.st.packs.studio.as_ref().map(|s| s.rel.clone());
    let mut opened: Option<String> = None;
    let mut out = Out::default();

    if show_br && two {
        egui::SidePanel::left("pk-browser")
            .resizable(true)
            .default_width(300.0)
            .width_range(290.0..=(w * 0.5).max(300.0))
            .show_separator_line(false)
            .frame(card(12.0))
            .show_inside(ui, |ui| opened = browser::draw(ui, cx, pack, active.as_deref()));
        egui::CentralPanel::default()
            .frame(Frame::none().inner_margin(Margin { left: 12.0, right: 0.0, top: 0.0, bottom: 0.0 }))
            .show_inside(ui, |ui| match cx.st.packs.studio.as_mut() {
                Some(s) => out = studio::draw(ui, s, true),
                None => empty_studio(ui, pack),
            });
    } else if show_br {
        card(12.0).show(ui, |ui| {
            ui.set_min_height(ui.available_height());
            ui.set_width(ui.available_width());
            opened = browser::draw(ui, cx, pack, active.as_deref());
        });
    } else if let Some(s) = cx.st.packs.studio.as_mut() {
        out = studio::draw(ui, s, false);
    }

    /* ---- what was asked for ---- */
    if let Some(rel) = opened {
        open_texture(cx, pack, &rel, !two);
    }
    if out.toggle_browser {
        cx.st.packs.show_browser = !cx.st.packs.show_browser;
    }
    if out.save {
        save_studio(cx, &pack.id);
    }
    if out.pick_picture {
        pick_file(cx, Pick::Picture, "Choose a picture", None);
    }
    if out.close {
        if cx.st.packs.unsaved() {
            cx.st.packs.dialog = Dialog::Unsaved(Leave::Texture);
        } else {
            cx.st.packs.studio = None;
        }
    }
    if top.back {
        if cx.st.packs.unsaved() {
            cx.st.packs.dialog = Dialog::Unsaved(Leave::AllPacks);
        } else {
            leave_pack(cx);
            return;
        }
    }
    if top.settings {
        let ps = &mut cx.st.packs;
        ps.edit_name = pack.name.clone();
        ps.edit_desc = pack.description.clone();
        ps.dialog = Dialog::Settings;
    }
    if top.icon {
        pick_file(cx, Pick::Icon, "Choose a pack icon", None);
    }
    if top.folder {
        crate::util::open_folder(&cx.h.app.pack_dir(&pack.id));
    }
    // anything that leaves the app with the pack must include the unsaved texture
    if top.export || top.use_in.is_some() {
        if cx.st.packs.unsaved() && !save_studio(cx, &pack.id) {
            return;
        }
    }
    if top.export {
        pick_file(cx, Pick::Export, "Export pack", Some(format!("{}.zip", pack.id)));
    }
    if let Some(inst_id) = top.use_in {
        let app = cx.h.app.clone();
        let pid = pack.id.clone();
        cx.h.spawn(move |h| match app.install_pack(&pid, &inst_id) {
            Ok(m) => h.toast(format!("{} Start the game to see it.", m), false),
            Err(e) => h.toast(e.to_string(), true),
        });
    }
}

/// Shown on the right while no texture is open.
fn empty_studio(ui: &mut Ui, pack: &PackInfo) {
    card(20.0).show(ui, |ui| {
        ui.set_min_height(ui.available_height());
        ui.set_width(ui.available_width());
        ui.vertical_centered(|ui| {
            ui.add_space((ui.available_height() / 2.0 - 150.0).max(10.0));
            ui.label(bold("Pick a texture to start painting", 22.0));
            ui.add_space(2.0);
            ui.label(reg(format!("{} is ready. Click any texture in the list.", pack.name), 14.0).color(MUTED()));
            ui.add_space(14.0);
            for (n, t) in [
                ("1", "Choose a block, item or mob on the left."),
                ("2", "Paint it. Everything saves into your pack."),
                ("3", "Press “Use in game” at the top to switch it on."),
            ] {
                ui.horizontal(|ui| {
                    ui.add_space((ui.available_width() / 2.0 - 190.0).max(0.0));
                    ui.label(bold(n, 15.0).color(ACCENT()));
                    ui.label(reg(t, 14.0));
                });
            }
            ui.add_space(16.0);
            ui.label(reg("Shortcuts:  B pencil · E eraser · G fill · I picker · L line · R box · [ ] brush size · Ctrl+Z undo · Ctrl+S save", 12.5).color(MUTED()));
        });
    });
}

/* ------------------------------------------------------------------ */
/* Dialogs                                                              */
/* ------------------------------------------------------------------ */

fn draw_dialogs(cx: &mut Cx) {
    let d = cx.st.packs.dialog;
    if d == Dialog::None {
        return;
    }
    let esc = cx.ctx.input(|i| i.key_pressed(Key::Escape));
    match d {
        Dialog::New => dialog_new(cx, esc),
        Dialog::Settings => dialog_settings(cx, esc),
        Dialog::Delete => dialog_delete(cx, esc),
        Dialog::Unsaved(l) => dialog_unsaved(cx, l, esc),
        Dialog::None => {}
    }
}

fn dialog_new(cx: &mut Cx, esc: bool) {
    let ctx = cx.ctx;
    let mut create = false;
    let mut cancel = esc;
    {
        let ps = &mut cx.st.packs;
        dialog(ctx, "pk-new", 480.0, |ui| {
            ui.label(bold("New texture pack", 20.0));
            ui.add_space(6.0);
            label(ui, "Name");
            field(ui, &mut ps.new_name, "e.g. My Cozy Pack", 420.0);
            label(ui, "Description (optional)");
            field(ui, &mut ps.new_desc, "What is this pack about?", 420.0);
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    label(ui, "Start from the textures of");
                    let sel = FORMATS[ps.new_ver.min(FORMATS.len() - 1)].0;
                    egui::ComboBox::from_id_salt("pk-new-ver").width(180.0).selected_text(reg(sel, 14.0)).show_ui(ui, |ui| {
                        for (i, (v, _)) in FORMATS.iter().enumerate() {
                            ui.selectable_value(&mut ps.new_ver, i, *v);
                        }
                    });
                });
                ui.add_space(12.0);
                ui.vertical(|ui| {
                    label(ui, "Texture size");
                    egui::ComboBox::from_id_salt("pk-new-res")
                        .width(180.0)
                        .selected_text(reg(format!("{0} × {0} px", ps.new_res), 14.0))
                        .show_ui(ui, |ui| {
                            for r in packs::RESOLUTIONS {
                                ui.selectable_value(&mut ps.new_res, r, format!("{0} × {0} px", r));
                            }
                        });
                });
            });
            hint(ui, "16 is the normal Minecraft look. Bigger sizes allow more detail.");
            ui.add_space(8.0);
            match button_row(ui, 40.0, &[("Create pack", Kind::Primary, true, 150.0), ("Cancel", Kind::Ghost, true, 100.0)]) {
                Some(0) => create = true,
                Some(_) => cancel = true,
                None => {}
            }
        });
    }
    if cancel {
        cx.st.packs.dialog = Dialog::None;
    }
    if create {
        let h = cx.h;
        let (name, desc, ver, res) = {
            let ps = &cx.st.packs;
            (ps.new_name.clone(), ps.new_desc.clone(), FORMATS[ps.new_ver.min(FORMATS.len() - 1)].0, ps.new_res)
        };
        match h.app.create_pack(&name, &desc, ver) {
            Ok(mut p) => {
                if res != p.res {
                    p.res = res;
                    if let Err(e) = h.app.save_pack(&p) {
                        h.toast(e.to_string(), true);
                    }
                }
                cx.st.packs.new_name.clear();
                cx.st.packs.new_desc.clear();
                refresh(cx);
                open_pack(cx, &p.id);
            }
            Err(e) => h.toast(e.to_string(), true),
        }
    }
}

/// Save the name and description typed in the settings dialog.
fn apply_meta(cx: &mut Cx) {
    let h = cx.h;
    let Some(pack) = cx.st.packs.sel.as_ref().and_then(|id| cx.st.packs.packs.iter().find(|p| p.id == *id)).cloned() else { return };
    let mut p = pack.clone();
    p.name = cx.st.packs.edit_name.trim().chars().take(60).collect();
    p.description = cx.st.packs.edit_desc.trim().chars().take(120).collect();
    if p.name.is_empty() {
        p.name = pack.name.clone();
    }
    if p.name != pack.name || p.description != pack.description {
        match h.app.save_pack(&p) {
            Ok(()) => refresh(cx),
            Err(e) => h.toast(e.to_string(), true),
        }
    }
}

fn dialog_settings(cx: &mut Cx, esc: bool) {
    let h = cx.h;
    let ctx = cx.ctx;
    let Some(pack) = cx.st.packs.sel.as_ref().and_then(|id| cx.st.packs.packs.iter().find(|p| p.id == *id)).cloned() else {
        cx.st.packs.dialog = Dialog::None;
        return;
    };
    let mut done = esc;
    let mut ver_change: Option<usize> = None;
    let mut res_change: Option<u32> = None;
    let mut want_icon = false;
    let mut want_delete = false;
    {
        let app = h.app.clone();
        let ps = &mut cx.st.packs;
        let mut budget = 2usize;
        let icon_tex = ps.thumbs.get(ctx, &format!("icon:{}", pack.id), &mut budget, || app.pack_icon_bytes(&pack.id));
        dialog(ctx, "pk-settings", 520.0, |ui| {
            ui.label(bold("Pack settings", 20.0));
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    let (r, _) = ui.allocate_exact_size(vec2(84.0, 84.0), Sense::hover());
                    pack_icon(ui.painter(), r, icon_tex.as_ref(), &pack.name);
                    if btn_small(ui, "Change icon", Kind::Ghost, true, vec2(84.0, 30.0)).clicked() {
                        want_icon = true;
                    }
                });
                ui.add_space(8.0);
                ui.vertical(|ui| {
                    label(ui, "Name");
                    field(ui, &mut ps.edit_name, "Pack name", 340.0);
                    label(ui, "Description");
                    field(ui, &mut ps.edit_desc, "What is this pack about?", 340.0);
                });
            });
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    label(ui, "Start from the textures of");
                    let cur = FORMATS.iter().position(|(v, _)| *v == pack.mc).unwrap_or(0);
                    let mut sel = cur;
                    egui::ComboBox::from_id_salt("pk-set-ver").width(200.0).selected_text(reg(FORMATS[cur].0, 14.0)).show_ui(ui, |ui| {
                        for (i, (v, _)) in FORMATS.iter().enumerate() {
                            ui.selectable_value(&mut sel, i, *v);
                        }
                    });
                    if sel != cur {
                        ver_change = Some(sel);
                    }
                    hint(ui, &format!("pack format {}", pack.format));
                });
                ui.add_space(12.0);
                ui.vertical(|ui| {
                    label(ui, "New textures open at");
                    egui::ComboBox::from_id_salt("pk-set-res")
                        .width(200.0)
                        .selected_text(reg(format!("{0} × {0} px", pack.res), 14.0))
                        .show_ui(ui, |ui| {
                            for r in packs::RESOLUTIONS {
                                if ui.selectable_label(pack.res == r, format!("{0} × {0} px", r)).clicked() {
                                    res_change = Some(r);
                                }
                            }
                        });
                    hint(ui, "16 is the normal Minecraft look");
                });
            });
            ui.add_space(10.0);
            ui.separator();
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                if btn(ui, "Done", Kind::Primary, true, vec2(110.0, 40.0)).clicked() {
                    done = true;
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if btn(ui, "Delete pack", Kind::Danger, true, vec2(130.0, 40.0)).clicked() {
                        want_delete = true;
                    }
                });
            });
        });
    }
    if let Some(i) = ver_change {
        let mut p = pack.clone();
        p.mc = FORMATS[i].0.to_string();
        match h.app.save_pack(&p) {
            Ok(()) => {
                refresh(cx);
                cx.st.packs.br.use_version(&p.mc);
                cx.st.packs.thumbs.forget_vanilla();
            }
            Err(e) => h.toast(e.to_string(), true),
        }
    }
    if let Some(r) = res_change {
        let mut p = pack.clone();
        p.res = r;
        match h.app.save_pack(&p) {
            Ok(()) => refresh(cx),
            Err(e) => h.toast(e.to_string(), true),
        }
    }
    if want_icon {
        pick_file(cx, Pick::Icon, "Choose a pack icon", None);
    }
    if want_delete {
        apply_meta(cx);
        cx.st.packs.dialog = Dialog::Delete;
    } else if done {
        apply_meta(cx);
        cx.st.packs.dialog = Dialog::None;
    }
}

fn dialog_delete(cx: &mut Cx, esc: bool) {
    let h = cx.h;
    let name = cx.st.packs.sel.as_ref().and_then(|id| cx.st.packs.packs.iter().find(|p| p.id == *id)).map(|p| p.name.clone()).unwrap_or_default();
    let mut yes = false;
    let mut no = esc;
    dialog(cx.ctx, "pk-delete", 440.0, |ui| {
        ui.label(bold(format!("Delete “{}”?", name), 20.0));
        ui.add_space(4.0);
        ui.label(reg("All of this pack's textures are removed from this computer. This cannot be undone.", 14.0).color(MUTED()));
        ui.add_space(10.0);
        match button_row(ui, 40.0, &[("Delete pack", Kind::Stop, true, 140.0), ("Keep it", Kind::Ghost, true, 110.0)]) {
            Some(0) => yes = true,
            Some(_) => no = true,
            None => {}
        }
    });
    if no {
        cx.st.packs.dialog = Dialog::None;
    }
    if yes {
        if let Some(id) = cx.st.packs.sel.clone() {
            match h.app.delete_pack(&id) {
                Ok(()) => {
                    h.toast("Pack deleted.", false);
                    cx.st.packs.dialog = Dialog::None;
                    leave_pack(cx);
                }
                Err(e) => h.toast(e.to_string(), true),
            }
        }
    }
}

fn dialog_unsaved(cx: &mut Cx, leave: Leave, esc: bool) {
    let name = cx.st.packs.studio.as_ref().map(|s| pretty(&s.rel)).unwrap_or_default();
    let mut save = false;
    let mut discard = false;
    let mut cancel = esc;
    dialog(cx.ctx, "pk-unsaved", 440.0, |ui| {
        ui.label(bold(format!("Save changes to “{}”?", name), 20.0));
        ui.add_space(4.0);
        ui.label(reg("You painted on this texture and have not saved it yet.", 14.0).color(MUTED()));
        ui.add_space(10.0);
        match button_row(
            ui,
            40.0,
            &[("Save", Kind::Primary, true, 100.0), ("Don't save", Kind::Danger, true, 120.0), ("Keep editing", Kind::Ghost, true, 130.0)],
        ) {
            Some(0) => save = true,
            Some(1) => discard = true,
            Some(_) => cancel = true,
            None => {}
        }
    });
    if cancel {
        cx.st.packs.dialog = Dialog::None;
    }
    if save || discard {
        if save {
            let Some(id) = cx.st.packs.sel.clone() else { return };
            if !save_studio(cx, &id) {
                return;
            }
        }
        cx.st.packs.dialog = Dialog::None;
        match leave {
            Leave::Texture => cx.st.packs.studio = None,
            Leave::AllPacks => leave_pack(cx),
        }
    }
}
