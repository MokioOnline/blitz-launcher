//! The texture browser: search, filter, and click any texture to open it in the studio.

use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use eframe::egui::{self, vec2, Align, Align2, Color32, Layout, Rect, Response, Sense, Stroke, TextureHandle, Ui};

use super::paint::*;
use crate::app::App;
use crate::gui::theme::*;
use crate::gui::widgets::*;
use crate::gui::Cx;
use crate::packs::{self, Jar, PackInfo, FORMATS};

const CATS: [&str; 6] = ["All", "Blocks", "Items", "Mobs", "Interface", "Other"];

fn cat_of(rel: &str) -> usize {
    match rel.split('/').next().unwrap_or("") {
        "block" | "blocks" => 1,
        "item" | "items" => 2,
        "entity" => 3,
        "gui" => 4,
        _ => 5,
    }
}

#[derive(Clone, Copy, PartialEq)]
pub enum Src {
    Mine,
    Vanilla,
}

pub struct Browser {
    pub src: Src,
    search: String,
    cat: usize,
    tile: f32,
    /// Textures already in the open pack.
    pub mine: Vec<String>,
    /// Which Minecraft version's textures the "Minecraft textures" tab shows.
    pub vanilla_mc: String,
    pub vanilla: Option<(String, Jar, Vec<String>)>,
    versions: Vec<String>,
    pub dl_busy: Arc<AtomicBool>,
    was_busy: bool,
}

impl Browser {
    pub fn new() -> Browser {
        Browser {
            src: Src::Vanilla,
            search: String::new(),
            cat: 0,
            tile: 84.0,
            mine: Vec::new(),
            vanilla_mc: String::new(),
            vanilla: None,
            versions: Vec::new(),
            dl_busy: Arc::new(AtomicBool::new(false)),
            was_busy: false,
        }
    }

    /// Start fresh for a pack that was just opened.
    pub fn open(&mut self, pack: &PackInfo, mine: Vec<String>) {
        self.search.clear();
        self.cat = 0;
        self.vanilla_mc = pack.mc.clone();
        self.vanilla = None;
        self.versions.clear();
        // new users want to start from the real textures
        self.src = if mine.is_empty() { Src::Vanilla } else { Src::Mine };
        self.mine = mine;
    }

    /// The pack now targets another Minecraft version.
    pub fn use_version(&mut self, mc: &str) {
        self.vanilla_mc = mc.to_string();
        self.vanilla = None;
    }

    /// Versions to offer: the ones packs can target, plus any whose files are already downloaded.
    fn version_list_from(&mut self, app: &App) -> Vec<String> {
        if self.versions.is_empty() {
            let mut v: Vec<String> = FORMATS.iter().map(|(v, _)| v.to_string()).collect();
            for d in app.vanilla_versions() {
                if !v.contains(&d) {
                    v.push(d);
                }
            }
            self.versions = v;
        }
        self.versions.clone()
    }
}

/* ------------------------------------------------------------------ */
/* Tiles                                                                */
/* ------------------------------------------------------------------ */

/// One texture: a rounded square with its name underneath. The open texture is outlined and
/// textures already in the pack carry a round check.
fn tile_card(ui: &mut Ui, tex: Option<&TextureHandle>, name: &str, edited: bool, active: bool, tw: f32, cap: f32) -> Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(tw, tw + cap), Sense::click());
    let hov = resp.hovered();
    let fill = if active {
        alpha(VIOLET(), 0.28)
    } else if hov {
        hover_fill()
    } else {
        PANEL2()
    };
    ui.painter().rect_filled(rect, 10.0, fill);
    if active {
        ui.painter().rect_stroke(rect, 10.0, Stroke::new(2.0_f32, ACCENT()));
    } else if hov {
        ui.painter().rect_stroke(rect, 10.0, Stroke::new(1.0_f32, line_hot()));
    }
    if let Some(t) = tex {
        let f = if hov { preview_frame(ui, frame_count(t)) } else { 0 };
        let art = Rect::from_min_size(rect.min, vec2(tw, tw)).shrink((tw * 0.14).max(6.0));
        draw_frame(ui.painter(), t, art, f, art.width());
    }
    let caption = fit(ui, name, font_reg(11.5), tw - 8.0);
    ui.painter().text(
        egui::pos2(rect.center().x, rect.bottom() - cap / 2.0 - 1.0),
        Align2::CENTER_CENTER,
        caption,
        font_reg(11.5),
        if active { TEXT() } else { MUTED() },
    );
    if edited {
        let c = rect.right_top() + vec2(-10.0, 10.0);
        ui.painter().circle_filled(c, 8.0, VIOLET());
        let st = Stroke::new(1.8_f32, Color32::WHITE);
        ui.painter().line_segment([c + vec2(-3.5, 0.5), c + vec2(-1.0, 3.0)], st);
        ui.painter().line_segment([c + vec2(-1.0, 3.0), c + vec2(3.5, -2.5)], st);
    }
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// The big, animated look at a texture shown while hovering a tile.
fn big_preview(ui: &mut Ui, t: &TextureHandle, rel: &str) {
    let n = frame_count(t);
    let [tw, th] = t.size();
    let (fw, fh) = (tw as f32, th as f32 / n as f32);
    let s = 220.0 / fw.max(fh).max(1.0);
    let (r, _) = ui.allocate_exact_size(vec2(220.0f32.max(fw * s), 220.0f32.max(fh * s)), Sense::hover());
    checker(ui.painter(), r, 10.0);
    let f = preview_frame(ui, n);
    draw_frame(ui.painter(), t, r, f, 220.0);
    ui.label(bold(pretty(rel), 14.0));
    let frames = if n > 1 { format!("  ·  {} frames", n) } else { String::new() };
    ui.label(reg(format!("{} × {} px{}", fw, fh, frames), 12.5).color(MUTED()));
    ui.label(reg(rel, 11.5).color(MUTED()));
}

/* ------------------------------------------------------------------ */
/* The browser pane                                                     */
/* ------------------------------------------------------------------ */

/// Draws the browser into `ui`. Returns the texture the user clicked, if any.
pub fn draw(ui: &mut Ui, cx: &mut Cx, pack: &PackInfo, active: Option<&str>) -> Option<String> {
    let h = cx.h;
    let ctx = cx.ctx;
    let app = h.app.clone();
    let ps = &mut cx.st.packs;
    let (br, thumbs) = (&mut ps.br, &mut ps.thumbs);

    // a download that just finished: forget what we knew so the new files get opened
    let busy = br.dl_busy.load(Ordering::SeqCst);
    if br.was_busy && !busy {
        br.versions.clear();
        br.vanilla = None;
        thumbs.forget_vanilla();
    }
    br.was_busy = busy;
    if busy {
        ctx.request_repaint_after(std::time::Duration::from_millis(400));
    }
    // open the Minecraft files of the chosen version if they are on disk
    {
        let want = br.vanilla_mc.clone();
        let want = if want.is_empty() { pack.mc.clone() } else { want };
        if br.vanilla.as_ref().map(|v| v.0 != want).unwrap_or(true) {
            br.vanilla = None;
            br.vanilla_mc = want.clone();
            let jar = app.vanilla_jar(&want);
            if jar.is_file() {
                match packs::open_vanilla(&jar) {
                    Ok((z, names)) => br.vanilla = Some((want, z, names)),
                    Err(e) => h.toast(format!("could not read the Minecraft files: {}", e), true),
                }
            }
        }
    }

    let mut open: Option<String> = None;
    let mut download: Option<String> = None;
    let mut drop_tex: Option<String> = None;

    /* ---- controls ---- */
    let mine_label = format!("In your pack ({})", br.mine.len());
    let sel = if br.src == Src::Mine { 0 } else { 1 };
    if let Some(i) = segmented(ui, "pk-src", &[mine_label.as_str(), "Minecraft textures"], sel) {
        br.src = if i == 0 { Src::Mine } else { Src::Vanilla };
    }
    ui.add_space(8.0);
    let fw = ui.available_width() - 6.0;
    field(ui, &mut br.search, "Search (try “stone” or “sword”)", fw);
    ui.add_space(2.0);
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
        for (i, c) in CATS.iter().enumerate() {
            if chip(ui, c, br.cat == i).clicked() {
                br.cat = i;
            }
        }
    });
    ui.add_space(2.0);
    ui.horizontal(|ui| {
        if br.src == Src::Vanilla {
            ui.label(reg("Version", 13.0).color(MUTED()));
            let versions = br.version_list_from(&app);
            egui::ComboBox::from_id_salt("pk-van-ver")
                .width(96.0)
                .selected_text(reg(br.vanilla_mc.clone(), 14.0))
                .show_ui(ui, |ui| {
                    for v in versions {
                        ui.selectable_value(&mut br.vanilla_mc, v.clone(), v);
                    }
                });
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.spacing_mut().slider_width = 80.0;
            ui.add(egui::Slider::new(&mut br.tile, 56.0..=150.0).show_value(false));
            ui.label(reg("Size", 13.0).color(MUTED()));
        });
    });
    ui.add_space(4.0);

    /* ---- which textures to list ---- */
    let needle = br.search.trim().to_lowercase();
    let cat = br.cat;
    let list: Vec<String> = {
        let source: Option<&Vec<String>> = match br.src {
            Src::Mine => Some(&br.mine),
            Src::Vanilla => br.vanilla.as_ref().map(|v| &v.2),
        };
        match source {
            Some(s) => s
                .iter()
                .filter(|r| (cat == 0 || cat_of(r) == cat) && (needle.is_empty() || r.contains(&needle)))
                .cloned()
                .collect(),
            None => Vec::new(),
        }
    };

    /* ---- empty states ---- */
    if br.src == Src::Vanilla && br.vanilla.is_none() {
        ui.add_space(16.0);
        ui.vertical_centered(|ui| {
            ui.label(bold("Get the Minecraft textures", 17.0));
            ui.label(reg(format!("Blitz needs the Minecraft {} files once to show you the real textures (about 25 MB).", br.vanilla_mc), 13.0).color(MUTED()));
            ui.add_space(6.0);
            let t = if busy { "Downloading…" } else { "Download textures" };
            if btn(ui, t, Kind::Primary, !busy, vec2(200.0, 42.0)).clicked() {
                download = Some(br.vanilla_mc.clone());
            }
            if busy {
                ui.add_space(4.0);
                progress(ui, 0, 0);
            }
        });
    } else if br.src == Src::Mine && br.mine.is_empty() {
        ui.add_space(16.0);
        ui.vertical_centered(|ui| {
            ui.label(bold("Nothing here yet", 17.0));
            ui.label(reg("Open “Minecraft textures” and click any texture to start painting it.", 13.0).color(MUTED()));
            ui.add_space(6.0);
            if btn(ui, "Browse Minecraft textures", Kind::Primary, true, vec2(240.0, 42.0)).clicked() {
                br.src = Src::Vanilla;
            }
        });
    } else if list.is_empty() {
        ui.add_space(12.0);
        ui.vertical_centered(|ui| ui.label(reg("No textures match your search.", 14.0).color(MUTED())));
    } else {
        let tip = if br.src == Src::Mine { "Right-click a texture to remove it from the pack." } else { "Hover a texture for a big, animated look." };
        hint(ui, &format!("{} textures. {}", list.len(), tip));
        ui.add_space(2.0);

        let gap = 8.0;
        let avail = (ui.available_width() - 14.0).max(60.0);
        let want = br.tile.clamp(56.0, 150.0);
        let cols = (((avail + gap) / (want + gap)).floor() as usize).max(1);
        let tw = ((avail - gap * (cols as f32 - 1.0)) / cols as f32).floor().max(40.0);
        let cap = 22.0;
        let rows = (list.len() + cols - 1) / cols;
        let mut budget = 24usize;
        let src = br.src;
        let mine_set: HashSet<String> = br.mine.iter().cloned().collect();
        let van_mc = br.vanilla_mc.clone();
        ui.spacing_mut().item_spacing = vec2(gap, gap);
        egui::ScrollArea::vertical().id_salt("pk-tex-grid").auto_shrink([false, false]).show_rows(ui, tw + cap, rows, |ui, range| {
            for row in range {
                ui.horizontal(|ui| {
                    for rel in &list[row * cols..((row + 1) * cols).min(list.len())] {
                        let tex = match src {
                            Src::Mine => {
                                let key = format!("m:{}:{}", pack.id, rel);
                                thumbs.get(ctx, &key, &mut budget, || app.read_pack_texture(&pack.id, rel))
                            }
                            Src::Vanilla => {
                                let key = format!("v:{}:{}", van_mc, rel);
                                let vj = &mut br.vanilla;
                                thumbs.get(ctx, &key, &mut budget, || vj.as_mut().and_then(|v| packs::read_vanilla(&mut v.1, rel)))
                            }
                        };
                        let edited = mine_set.contains(rel);
                        let is_active = active == Some(rel.as_str());
                        let r = tile_card(ui, tex.as_ref(), &pretty(rel), edited, is_active, tw, cap);
                        let r = match &tex {
                            Some(t) => r.on_hover_ui(|ui| big_preview(ui, t, rel)),
                            None => r.on_hover_text(rel.as_str()),
                        };
                        if r.clicked() {
                            open = Some(rel.clone());
                        }
                        if src == Src::Mine {
                            r.context_menu(|ui| {
                                if ui.button("Remove from pack").clicked() {
                                    drop_tex = Some(rel.clone());
                                    ui.close_menu();
                                }
                            });
                        }
                    }
                });
            }
        });
    }

    /* ---- actions ---- */
    if let Some(mc) = download {
        let flag = br.dl_busy.clone();
        flag.store(true, Ordering::SeqCst);
        h.toast(format!("Downloading Minecraft {} textures…", mc), false);
        let app = app.clone();
        h.spawn(move |h| {
            h.report(app.download_vanilla(&mc), "Textures ready.");
            flag.store(false, Ordering::SeqCst);
            h.repaint();
        });
    }
    if let Some(rel) = drop_tex {
        let _ = app.remove_pack_texture(&pack.id, &rel);
        thumbs.forget(&format!("m:{}:{}", pack.id, rel));
        br.mine = app.list_pack_textures(&pack.id);
    }
    open
}
