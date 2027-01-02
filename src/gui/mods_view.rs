//! Mod browser (Modrinth and CurseForge) and the installed-mods list.
//!
//! The browser keeps memory low by showing a sliding window of the results: it loads the next page
//! by itself as you scroll down and the previous one as you scroll back up, and lets go of the
//! pages (and their icons) that are far out of sight. The rows that were let go are replaced by empty
//! space of the same height, so the scroll bar and your position do not jump. Leaving the page frees
//! everything.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::{Duration, Instant};

use eframe::egui::{self, Margin, Sense, Stroke, Ui};

use super::dialogs::{loader_name, ConfirmAction, ConfirmDlg};
use super::images::ImageCache;
use super::state::Handle;
use super::theme::*;
use super::widgets::*;
use super::{Cx, View};
use crate::app::InstView;
use crate::mods::{Hit, ModEntry, SearchParams, CATEGORIES, CF_SORTS, PACK_CATEGORIES, SORTS};
use crate::util::{self, Result};

/// How many results a search call returns (both Modrinth and CurseForge are asked for 20).
const PAGE: usize = 20;
/// The most results kept at once: three pages. Older ones are dropped as new ones arrive.
const WINDOW: usize = 3 * PAGE;
/// Neither site serves results beyond this many.
const MAX_RESULTS: i64 = 9000;
/// How far (in pixels) outside the visible area rows are still prepared and loaded.
const LOOKAHEAD: f32 = 360.0;
/// A guess for the height of one row until the real one has been measured.
const ROW_GUESS: f32 = 100.0;

/// Which part of the result list a search call is for.
#[derive(Clone, Copy, PartialEq)]
enum Dir {
    /// A new search: start from the top.
    Reset,
    /// The page after the ones held.
    Next,
    /// The page before the ones held.
    Prev,
}

enum Msg {
    Search(u64, Dir, Result<(Vec<Hit>, i64)>),
    Installed(String, Result<Vec<ModEntry>>),
    Install(String, String, Result<Vec<ModEntry>>),
}

#[derive(PartialEq, Clone, Copy)]
enum Tab {
    Browse,
    Installed,
}

pub struct ModsState {
    /// This browser is for texture packs (not mods).
    pub pack: bool,
    pub target: String,
    tab: Tab,
    q: String,
    index: usize,
    cat: usize,
    compat: bool,
    /// Browsing CurseForge instead of Modrinth.
    cf: bool,
    /// The window of results that is held: results `base .. base + hits.len()` of the search.
    hits: Vec<Hit>,
    /// How many results come before the window (always a multiple of `PAGE`).
    base: usize,
    /// Measured height of one result row, for the space left by rows that were let go.
    pitch: Option<f32>,
    /// Something was loaded since the page was last left.
    active: bool,
    /// Rows were dropped since the icons were last tidied.
    trimmed: bool,
    total: i64,
    tok: u64,
    loading: bool,
    installed: Vec<ModEntry>,
    keys: HashSet<String>,
    busy: HashSet<String>,
    search_at: Option<Instant>,
    last_q: String,
    err: String,
    pub installed_dirty: bool,
    tx: Sender<Msg>,
    rx: Receiver<Msg>,
}

impl ModsState {
    /// Let go of everything that was loaded for browsing. Returns whether there was anything
    /// (so the caller knows to free the icons too).
    pub fn unload(&mut self) -> bool {
        if !self.active {
            return false;
        }
        self.active = false;
        self.hits = Vec::new();
        self.installed = Vec::new();
        self.keys = HashSet::new();
        self.base = 0;
        self.total = 0;
        self.loading = false;
        self.tok += 1; // answers that are still on their way are ignored
        while self.rx.try_recv().is_ok() {}
        true
    }

    /// The browser of the Texture Packs page.
    pub fn for_packs() -> ModsState {
        let mut m = ModsState::new();
        m.pack = true;
        m
    }

    pub fn new() -> ModsState {
        let (tx, rx) = channel();
        ModsState {
            pack: false,
            target: String::new(),
            tab: Tab::Browse,
            q: String::new(),
            index: 0,
            cat: 0,
            compat: true,
            cf: false,
            hits: Vec::new(),
            base: 0,
            pitch: None,
            active: false,
            trimmed: false,
            total: 0,
            tok: 0,
            loading: false,
            installed: Vec::new(),
            keys: HashSet::new(),
            busy: HashSet::new(),
            search_at: None,
            last_q: String::new(),
            err: String::new(),
            installed_dirty: false,
            tx,
            rx,
        }
    }
}

fn modable(cx: &Cx, pack: bool) -> Vec<InstView> {
    cx.snap
        .instances
        .iter()
        // mods need a mod loader; texture packs work in every instance
        .filter(|i| if pack { i.inst.loader != crate::rustclient::LOADER && !crate::bedrock::is_bedrock(&i.inst.loader) } else { crate::mods::is_modded(&i.inst.loader) })
        .cloned()
        .collect()
}

pub fn open_mods(cx: &mut Cx, id: Option<String>) {
    if let Some(id) = id {
        cx.st.mods.target = id;
    }
    let ok = modable(cx, false).iter().any(|i| i.inst.id == cx.st.mods.target);
    if !ok {
        cx.st.mods.target.clear();
    }
    cx.st.view = View::Mods;
    cx.st.console_id.clear();
    cx.h.set_console("");
    cx.st.mods.active = true;
    load_installed(cx.h, &mut cx.st.mods);
    search(cx.h, &mut cx.st.mods, Dir::Reset);
}

fn load_installed(h: &Handle, m: &mut ModsState) {
    let t = m.target.clone();
    m.keys.clear();
    m.installed.clear();
    m.installed_dirty = false;
    if t.is_empty() {
        return;
    }
    let tx = m.tx.clone();
    let pack = m.pack;
    h.spawn(move |h| {
        let res = if pack { h.app.list_rpacks(&t) } else { h.app.list_mods(&t) };
        let _ = tx.send(Msg::Installed(t, res));
        h.repaint();
    });
}

fn search(h: &Handle, m: &mut ModsState, dir: Dir) {
    if dir == Dir::Reset {
        m.hits = Vec::new();
        m.base = 0;
        m.total = 0;
        m.trimmed = true;
    }
    let offset = match dir {
        Dir::Reset => 0,
        Dir::Next => m.base + m.hits.len(),
        Dir::Prev => m.base.saturating_sub(PAGE),
    };
    m.tok += 1;
    let tok = m.tok;
    m.loading = true;
    m.err.clear();
    m.last_q = m.q.clone();
    let curseforge = m.cf;
    let pack = m.pack;
    let cats: &[(&str, &str)] = if pack { &PACK_CATEGORIES } else { &CATEGORIES };
    let (q, index, category, compat, target) = (
        m.q.trim().to_string(),
        (if curseforge { CF_SORTS[m.index].0 } else { SORTS[m.index].0 }).to_string(),
        if curseforge { String::new() } else { cats[m.cat].0.to_string() },
        m.compat,
        m.target.clone(),
    );
    let tx = m.tx.clone();
    h.spawn(move |h| {
        let instance = if target.is_empty() { None } else { h.app.load_instance(&target).ok() };
        let p = SearchParams { query: q, instance, compat, index, offset, category, curseforge, pack };
        let res = h.app.search_mods(&p);
        let _ = tx.send(Msg::Search(tok, dir, res));
        h.repaint();
    });
}

fn install(h: &Handle, m: &mut ModsState, hit: &Hit) {
    m.busy.insert(hit.id.clone());
    let (t, pid, title, tx, pack) = (m.target.clone(), hit.id.clone(), hit.title.clone(), m.tx.clone(), m.pack);
    h.spawn(move |h| {
        let res = if pack { h.app.install_rpack(&t, &pid) } else { h.app.install_mod(&t, &pid) };
        match &res {
            Ok(added) => {
                let mut msg = format!("Installed {}", title);
                if added.len() > 1 {
                    let d = added.len() - 1;
                    msg.push_str(&format!(" and {} required {}", d, if d == 1 { "dependency" } else { "dependencies" }));
                }
                h.toast(msg, false);
            }
            Err(e) => h.toast(e.to_string(), true),
        }
        let _ = tx.send(Msg::Install(t.clone(), pid, res));
        let list = if pack { h.app.list_rpacks(&t) } else { h.app.list_mods(&t) };
        let _ = tx.send(Msg::Installed(t, list));
        h.repaint();
    });
}

/// Copy .jar files (picked or dropped) into the selected instance.
pub fn add_jars(h: &Handle, target: &str, paths: Vec<PathBuf>) {
    if target.is_empty() {
        h.toast("Pick a modded (Fabric, Quilt, Forge or NeoForge) instance first.", true);
        return;
    }
    let t = target.to_string();
    h.spawn(move |h| {
        let mut ok = 0;
        for p in paths {
            let name = p.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
            if !name.to_lowercase().ends_with(".jar") {
                h.toast(format!("{} is not a .jar file.", name), true);
                continue;
            }
            match h.app.add_mod_file(&t, &p) {
                Ok(_) => ok += 1,
                Err(e) => h.toast(format!("{}: {}", name, e), true),
            }
        }
        if ok > 0 {
            h.toast(format!("Added {} mod{}.", ok, if ok == 1 { "" } else { "s" }), false);
        }
        h.repaint();
    });
}

/// Copy .zip texture packs (picked or dropped) into the selected instance.
pub fn add_packs(h: &Handle, target: &str, paths: Vec<PathBuf>) {
    if target.is_empty() {
        h.toast("Pick an instance first.", true);
        return;
    }
    let t = target.to_string();
    h.spawn(move |h| {
        let mut ok = 0;
        for p in paths {
            let name = p.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
            if !name.to_lowercase().ends_with(".zip") {
                h.toast(format!("{} is not a .zip file.", name), true);
                continue;
            }
            match h.app.add_rpack_file(&t, &p) {
                Ok(_) => ok += 1,
                Err(e) => h.toast(format!("{}: {}", name, e), true),
            }
        }
        if ok > 0 {
            h.toast(format!("Added {} texture pack{}.", ok, if ok == 1 { "" } else { "s" }), false);
        }
        h.repaint();
    });
}

fn poll(cx: &mut Cx) {
    let m = &mut cx.st.mods;
    let mut reload = false;
    while let Ok(msg) = m.rx.try_recv() {
        match msg {
            Msg::Search(tok, dir, res) => {
                if tok != m.tok {
                    continue;
                }
                m.loading = false;
                match res {
                    Ok((hits, total)) => {
                        m.total = total;
                        match dir {
                            Dir::Reset => m.hits = hits,
                            Dir::Next => {
                                if hits.is_empty() {
                                    // the site has no more: stop asking
                                    m.total = (m.base + m.hits.len()) as i64;
                                }
                                m.hits.extend(hits);
                                // let go of the oldest pages from the top
                                while m.hits.len() > WINDOW {
                                    m.hits.drain(..PAGE);
                                    m.base += PAGE;
                                    m.trimmed = true;
                                }
                            }
                            Dir::Prev => {
                                m.base = m.base.saturating_sub(PAGE);
                                let _ = m.hits.splice(..0, hits);
                                // let go of the newest page from the bottom (it may be a short one)
                                while m.hits.len() > WINDOW {
                                    let cut = (m.hits.len() - 1) % PAGE + 1;
                                    let keep = m.hits.len() - cut;
                                    m.hits.truncate(keep);
                                    m.trimmed = true;
                                }
                            }
                        }
                    }
                    Err(e) => m.err = e.to_string(),
                }
            }
            Msg::Installed(t, res) => {
                if t == m.target {
                    if let Ok(list) = res {
                        m.keys = list.iter().filter(|e| !e.project_id.is_empty()).map(|e| e.project_id.clone()).collect();
                        m.installed = list;
                    }
                }
            }
            Msg::Install(_, pid, _) => {
                m.busy.remove(&pid);
            }
        }
    }
    if m.installed_dirty {
        reload = true;
    }
    if reload {
        // a removal was started; give it a moment, then re-read the folder
        m.installed_dirty = false;
        let t = m.target.clone();
        let tx = m.tx.clone();
        let pack = m.pack;
        cx.h.spawn(move |h| {
            std::thread::sleep(Duration::from_millis(400));
            let res = if pack { h.app.list_rpacks(&t) } else { h.app.list_mods(&t) };
            let _ = tx.send(Msg::Installed(t, res));
            h.repaint();
        });
    }
}

pub fn draw_mods(ui: &mut Ui, cx: &mut Cx, icons: &ImageCache) {
    draw_browser(ui, cx, icons, false);
}

/// The Browse and Installed tabs of the Texture Packs page: the same browser as for mods, filled with
/// texture packs. It borrows the mod browser's code by swapping in its own state for the frame.
pub fn draw_pack_tab(ui: &mut Ui, cx: &mut Cx, icons: &ImageCache, installed: bool) {
    std::mem::swap(&mut cx.st.mods, &mut cx.st.pack_mods);
    if !cx.st.mods.active {
        let ok = modable(cx, true).iter().any(|i| i.inst.id == cx.st.mods.target);
        if !ok {
            cx.st.mods.target.clear();
        }
        cx.st.mods.active = true;
        load_installed(cx.h, &mut cx.st.mods);
        search(cx.h, &mut cx.st.mods, Dir::Reset);
    }
    cx.st.mods.tab = if installed { Tab::Installed } else { Tab::Browse };
    draw_browser(ui, cx, icons, true);
    std::mem::swap(&mut cx.st.mods, &mut cx.st.pack_mods);
}

fn draw_browser(ui: &mut Ui, cx: &mut Cx, icons: &ImageCache, embedded: bool) {
    cx.st.mods.active = true;
    let pack = cx.st.mods.pack;
    let nouns = if pack { "texture packs" } else { "mods" };
    poll(cx);
    if cx.st.mods.trimmed {
        // results were let go: let go of their icons too (the installed list's icons stay)
        cx.st.mods.trimmed = false;
        let m = &cx.st.mods;
        let keep: HashSet<&str> = m.hits.iter().map(|x| x.icon.as_str()).chain(m.installed.iter().map(|e| e.icon_url.as_str())).collect();
        icons.retain(&|k| keep.contains(k));
    }
    let h = cx.h;
    let w = ui.available_width();
    let mods = modable(cx, pack);
    let mut new_target: Option<String> = None;
    let mut pick_jar = false;
    if !embedded {
        page_header(ui, "Mods", "Browse Modrinth and CurseForge and install straight into an instance.");
    }
    ui.horizontal(|ui| {
        ui.label(reg("Instance", 14.0).color(MUTED()));
        let cur = mods
            .iter()
            .find(|i| i.inst.id == cx.st.mods.target)
            .map(|i| format!("{} ({} {})", i.inst.name, loader_name(&i.inst.loader), i.inst.mc))
            .unwrap_or_else(|| "None (browse only)".to_string());
        egui::ComboBox::from_id_salt("m-target").width(260.0).selected_text(reg(cur, 14.0)).show_ui(ui, |ui| {
            if ui.selectable_label(cx.st.mods.target.is_empty(), "None (browse only)").clicked() {
                new_target = Some(String::new());
            }
            for i in mods.iter() {
                let t = format!("{} ({} {})", i.inst.name, loader_name(&i.inst.loader), i.inst.mc);
                if ui.selectable_label(cx.st.mods.target == i.inst.id, t).clicked() {
                    new_target = Some(i.inst.id.clone());
                }
            }
        });
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if btn(ui, if pack { "Add .zip file" } else { "Add .jar file" }, Kind::Ghost, true, egui::vec2(138.0, 40.0)).clicked() {
                pick_jar = true;
            }
        });
    });
    if let Some(t) = new_target {
        cx.st.mods.target = t;
        load_installed(h, &mut cx.st.mods);
        search(h, &mut cx.st.mods, Dir::Reset);
    }
    if pick_jar {
        let t = cx.st.mods.target.clone();
        h.spawn(move |h| {
            if pack {
                if let Some(files) = rfd::FileDialog::new().set_title("Add texture packs").add_filter("Texture packs", &["zip"]).pick_files() {
                    add_packs(&h, &t, files);
                }
            } else if let Some(files) = rfd::FileDialog::new().set_title("Add mods").add_filter("Mods", &["jar"]).pick_files() {
                add_jars(&h, &t, files);
            }
        });
    }
    if !embedded {
        ui.horizontal(|ui| {
            ui.selectable_value(&mut cx.st.mods.tab, Tab::Browse, med("Browse", 14.0));
            ui.selectable_value(&mut cx.st.mods.tab, Tab::Installed, med("Installed", 14.0));
        });
    }
    if cx.st.mods.tab == Tab::Installed {
        draw_installed(ui, cx, icons, w);
        return;
    }

    // filters
    let mut do_search = false;
    {
        let m = &mut cx.st.mods;
        ui.horizontal(|ui| {
            ui.label(reg("Source", 14.0).color(MUTED()));
            let was = m.cf;
            ui.selectable_value(&mut m.cf, false, med("Modrinth", 14.0));
            ui.selectable_value(&mut m.cf, true, med("CurseForge", 14.0));
            if was != m.cf {
                m.cat = 0;
                do_search = true;
            }
        });
        ui.horizontal(|ui| {
            let qw = (w - 190.0 - 170.0 - 150.0 - 30.0).max(160.0);
            field(ui, &mut m.q, &format!("Search all {} {}…", if m.cf { "CurseForge" } else { "Modrinth" }, nouns), qw);
            let old = m.index;
            let sorts: &[(&str, &str)] = if m.cf { &CF_SORTS } else { &SORTS };
            egui::ComboBox::from_id_salt("m-index").width(150.0).selected_text(reg(sorts[m.index].1, 14.0)).show_ui(ui, |ui| {
                for (k, s) in sorts.iter().enumerate() {
                    ui.selectable_value(&mut m.index, k, s.1);
                }
            });
            if old != m.index {
                do_search = true;
            }
            if !m.cf {
                // (CurseForge has its own categories; only Modrinth's are offered here)
                let oldc = m.cat;
                let cats: &[(&str, &str)] = if pack { &PACK_CATEGORIES } else { &CATEGORIES };
                egui::ComboBox::from_id_salt("m-cat").width(170.0).selected_text(reg(cats[m.cat].1, 14.0)).show_ui(ui, |ui| {
                    for (k, s) in cats.iter().enumerate() {
                        ui.selectable_value(&mut m.cat, k, s.1);
                    }
                });
                if oldc != m.cat {
                    do_search = true;
                }
            }
            let oc = m.compat;
            ui.checkbox(&mut m.compat, reg("Only compatible", 13.5));
            if oc != m.compat {
                do_search = true;
            }
        });
        if m.q != m.last_q && m.search_at.is_none() {
            m.search_at = Some(Instant::now() + Duration::from_millis(350));
        }
        if let Some(at) = m.search_at {
            if Instant::now() >= at {
                m.search_at = None;
                do_search = true;
            } else {
                cx.ctx.request_repaint_after(Duration::from_millis(120));
            }
        }
    }
    if do_search {
        search(h, &mut cx.st.mods, Dir::Reset);
    }

    // the part of the page that is on screen, plus some room: rows in it are prepared and loaded
    let band = ui.clip_rect().expand2(egui::vec2(0.0, LOOKAHEAD));
    let m = &cx.st.mods;
    let shown_total = m.total.min(MAX_RESULTS);
    let (count, col) = if m.total > 0 {
        (format!("{} {} found", num_commas(m.total), nouns), MUTED())
    } else if m.loading {
        ("Searching…".to_string(), MUTED())
    } else if !m.err.is_empty() {
        (m.err.clone(), DANGER())
    } else {
        (format!("No {} found", nouns), MUTED())
    };
    ui.label(reg(count, 12.5).color(col));

    let mut to_install: Option<Hit> = None;
    let mut to_open: Option<String> = None;
    let mut retry = false;
    let target_set = !m.target.is_empty();
    let pitch = m.pitch.unwrap_or(ROW_GUESS);

    // results that were let go from the top are replaced by space of the same height
    let start_y = ui.cursor().top();
    if m.base > 0 {
        ui.add_space(m.base as f32 * pitch);
    }
    let top_y = ui.cursor().top();
    for hit in m.hits.iter() {
        let row = egui::Rect::from_min_size(ui.cursor().min, egui::vec2(w, pitch));
        // icons are only fetched for rows that are (nearly) in view
        let near = band.intersects(row);
        hit_row(ui, icons, hit, w, near, target_set, m.keys.contains(&hit.id), m.busy.contains(&hit.id), &mut to_install, &mut to_open);
    }
    let end_y = ui.cursor().top();
    let new_pitch = if m.pitch.is_none() && m.hits.len() >= 2 { Some((end_y - top_y) / m.hits.len() as f32) } else { None };

    // what to load next: the next page when the end is near, the previous one when the top is
    let held_end = (m.base + m.hits.len()) as i64;
    let ready = !m.loading && m.err.is_empty();
    let want_next = ready && held_end < shown_total && end_y < band.bottom();
    let want_prev = ready && m.base > 0 && !m.hits.is_empty() && top_y > band.top();
    // scrolled far above what is held (the scroll bar was dragged): go straight there
    let jump_to = if ready && m.base > 0 && band.bottom() < top_y - PAGE as f32 * pitch {
        let row = ((ui.clip_rect().top() - start_y) / pitch).max(0.0) as usize;
        Some((row / PAGE * PAGE).min(m.base))
    } else {
        None
    };
    if m.loading && !m.hits.is_empty() {
        ui.vertical_centered(|ui| hint(ui, "Loading…"));
    } else if !m.err.is_empty() && !m.hits.is_empty() {
        ui.vertical_centered(|ui| {
            ui.label(reg(m.err.clone(), 12.5).color(DANGER()));
            if btn(ui, "Try again", Kind::Ghost, true, egui::vec2(120.0, 36.0)).clicked() {
                retry = true;
            }
        });
    }
    ui.add_space(6.0);
    egui::Frame::none().stroke(Stroke::new(1.0_f32, DIALOG_LINE())).rounding(14.0).inner_margin(Margin::same(28.0)).show(ui, |ui| {
        ui.set_width(w - 58.0);
        ui.vertical_centered(|ui| {
            ui.label(
                reg(if pack { "Downloaded a .zip somewhere else? Drop it here to add it to the selected instance" } else { "Downloaded a .jar somewhere else? Drop it here to add it to the selected instance" }, 14.0)
                    .color(MUTED()),
            );
        });
    });
    if m.loading || want_next || want_prev {
        // keep frames coming while a page is on its way
        cx.ctx.request_repaint_after(Duration::from_millis(100));
    }
    if let Some(p) = new_pitch.filter(|p| (40.0..300.0).contains(p)) {
        cx.st.mods.pitch = Some(p);
    }
    if let Some(hit) = to_install {
        install(h, &mut cx.st.mods, &hit);
    }
    if let Some(u) = to_open {
        if let Err(e) = util::open_allowed_url(&u) {
            h.toast(e.to_string(), true);
        }
    }
    if retry {
        cx.st.mods.err.clear();
    } else if let Some(base) = jump_to {
        let m = &mut cx.st.mods;
        m.base = base;
        m.hits = Vec::new();
        m.trimmed = true;
    } else if want_next {
        search(h, &mut cx.st.mods, Dir::Next);
    } else if want_prev {
        search(h, &mut cx.st.mods, Dir::Prev);
    }
}

#[allow(clippy::too_many_arguments)]
fn hit_row(
    ui: &mut Ui,
    icons: &ImageCache,
    hit: &Hit,
    w: f32,
    near: bool,
    target_set: bool,
    has: bool,
    busy: bool,
    to_install: &mut Option<Hit>,
    to_open: &mut Option<String>,
) {
    egui::Frame::none()
        .fill(alpha(PANEL(), 0.85))
        .rounding(16.0)
        .stroke(Stroke::new(1.0_f32, LINE()))
        .inner_margin(Margin::same(16.0))
        .show(ui, |ui| {
            ui.set_width(w - 34.0);
            ui.horizontal_top(|ui| {
                draw_icon(ui, icons, &hit.icon, near);
                let body_w = w - 34.0 - 60.0 - 16.0 - 150.0 - 16.0;
                ui.vertical(|ui| {
                    ui.set_width(body_w.max(120.0));
                    ui.spacing_mut().item_spacing.y = 4.0;
                    ui.horizontal(|ui| {
                        ui.label(bold(fit(ui, &hit.title, font_bold(15.0), body_w - 120.0), 15.0));
                        ui.label(reg(format!("by {}", hit.author), 12.5).color(MUTED()));
                    });
                    ui.label(reg(fit(ui, &hit.description, font_reg(13.0), body_w * 1.8), 13.0).color(MUTED()));
                    ui.horizontal(|ui| {
                        let stats = if hit.follows > 0 {
                            format!("{} downloads   {} follows", num_short(hit.downloads), num_short(hit.follows))
                        } else {
                            format!("{} downloads", num_short(hit.downloads))
                        };
                        ui.label(reg(stats, 12.0).color(MUTED()));
                        for c in hit.categories.iter().take(4) {
                            tag(ui, c, overlay(0.07), MUTED());
                        }
                    });
                });
                ui.with_layout(egui::Layout::top_down(egui::Align::Max), |ui| {
                    let label = if hit.external_only {
                        "On CurseForge"
                    } else if has {
                        "Installed"
                    } else if busy {
                        "Installing…"
                    } else {
                        "Install"
                    };
                    // a mod whose author does not allow other apps to download it is opened on the site
                    let enabled = hit.external_only || (target_set && !has && !busy);
                    if btn(ui, label, Kind::Primary, enabled, egui::vec2(120.0, 36.0)).clicked() {
                        if hit.external_only {
                            *to_open = Some(hit.url());
                        } else {
                            *to_install = Some(hit.clone());
                        }
                    }
                    if !hit.slug.is_empty() {
                        let site = if hit.source == "curseforge" { "View on CurseForge" } else { "View on Modrinth" };
                        let r = ui.add(egui::Label::new(reg(site, 12.0).color(ACCENT())).sense(Sense::click()));
                        if r.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                            *to_open = Some(hit.url());
                        }
                    }
                });
            });
        });
}

fn draw_icon(ui: &mut Ui, icons: &ImageCache, url: &str, load: bool) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(60.0, 60.0), Sense::hover());
    ui.painter().rect_filled(rect, 14.0, PANEL2());
    if !load {
        return;
    }
    if let Some(t) = icons.get_tex(url) {
        egui::Image::new((t.id(), egui::vec2(60.0, 60.0))).rounding(14.0).paint_at(ui, rect);
    }
}

fn draw_installed(ui: &mut Ui, cx: &mut Cx, icons: &ImageCache, w: f32) {
    let m = &cx.st.mods;
    let pack = m.pack;
    if m.target.is_empty() {
        let t = if pack { "Pick an instance above to see its texture packs." } else { "Pick a modded instance above to see its mods." };
        ui.label(reg(t, 12.5).color(MUTED()));
        return;
    }
    if m.installed.is_empty() {
        let t = if pack {
            "No texture packs installed yet. Use Browse to add some, or “Add .zip file”."
        } else {
            "No mods installed yet. Use Browse to add some, or “Add .jar file”."
        };
        ui.label(reg(t, 12.5).color(MUTED()));
        return;
    }
    if pack {
        ui.label(reg("Turn a pack on inside Minecraft: Options → Resource Packs.", 12.5).color(MUTED()));
    }
    let target = m.target.clone();
    let list: Vec<ModEntry> = m.installed.clone();
    let mut remove: Option<ModEntry> = None;
    for e in list.iter() {
        egui::Frame::none()
            .fill(alpha(PANEL(), 0.85))
            .rounding(16.0)
            .stroke(Stroke::new(1.0_f32, LINE()))
            .inner_margin(Margin::same(16.0))
            .show(ui, |ui| {
                ui.set_width(w - 34.0);
                ui.horizontal(|ui| {
                    draw_icon(ui, icons, &e.icon_url, true);
                    ui.vertical(|ui| {
                        ui.horizontal(|ui| {
                            ui.label(bold(e.title.clone(), 15.0));
                            if !e.version.is_empty() {
                                ui.label(reg(e.version.clone(), 12.5).color(MUTED()));
                            }
                        });
                        ui.horizontal(|ui| {
                            ui.label(reg(e.file.clone(), 12.0).color(MUTED()));
                            if e.managed {
                                tag(ui, if e.source == "curseforge" { "CurseForge" } else { "Modrinth" }, overlay(0.07), TEXT());
                            }
                            if e.dependency {
                                tag(ui, "dependency", overlay(0.07), MUTED());
                            }
                            if !e.managed {
                                tag(ui, "added from a site or file", overlay(0.07), MUTED());
                            }
                        });
                    });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if btn(ui, "Remove", Kind::Danger, true, egui::vec2(100.0, 36.0)).clicked() {
                            remove = Some(e.clone());
                        }
                    });
                });
            });
    }
    if let Some(e) = remove {
        cx.st.confirm = Some(ConfirmDlg {
            title: if pack { "Remove texture pack".into() } else { "Remove mod".into() },
            msg: format!("Remove {}?", e.title),
            ok: "Remove".into(),
            danger: true,
            action: if pack { ConfirmAction::RemovePack(target, e.file) } else { ConfirmAction::RemoveMod(target, e.file) },
        });
    }
    let _ = HashMap::<u8, u8>::new();
}
