//! Mod browser (Modrinth and CurseForge) and the installed-mods list.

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
use crate::mods::{Hit, ModEntry, SearchParams, CATEGORIES, CF_SORTS, SORTS};
use crate::util::{self, Result};

enum Msg {
    Search(u64, Result<(Vec<Hit>, i64)>),
    Installed(String, Result<Vec<ModEntry>>),
    Install(String, String, Result<Vec<ModEntry>>),
}

#[derive(PartialEq, Clone, Copy)]
enum Tab {
    Browse,
    Installed,
}

pub struct ModsState {
    pub target: String,
    tab: Tab,
    q: String,
    index: usize,
    cat: usize,
    compat: bool,
    /// Browsing CurseForge instead of Modrinth.
    cf: bool,
    hits: Vec<Hit>,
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
    pub fn new() -> ModsState {
        let (tx, rx) = channel();
        ModsState {
            target: String::new(),
            tab: Tab::Browse,
            q: String::new(),
            index: 0,
            cat: 0,
            compat: true,
            cf: false,
            hits: Vec::new(),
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

fn modable(cx: &Cx) -> Vec<InstView> {
    cx.snap
        .instances
        .iter()
        .filter(|i| crate::mods::is_modded(&i.inst.loader))
        .cloned()
        .collect()
}

pub fn open_mods(cx: &mut Cx, id: Option<String>) {
    if let Some(id) = id {
        cx.st.mods.target = id;
    }
    let ok = modable(cx).iter().any(|i| i.inst.id == cx.st.mods.target);
    if !ok {
        cx.st.mods.target.clear();
    }
    cx.st.view = View::Mods;
    cx.st.console_id.clear();
    cx.h.set_console("");
    load_installed(cx.h, &mut cx.st.mods);
    search(cx.h, &mut cx.st.mods, true);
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
    h.spawn(move |h| {
        let res = h.app.list_mods(&t);
        let _ = tx.send(Msg::Installed(t, res));
        h.repaint();
    });
}

fn search(h: &Handle, m: &mut ModsState, reset: bool) {
    if reset {
        m.hits.clear();
        m.total = 0;
    }
    m.tok += 1;
    let tok = m.tok;
    m.loading = true;
    m.err.clear();
    m.last_q = m.q.clone();
    let curseforge = m.cf;
    let (q, index, category, compat, offset, target) = (
        m.q.trim().to_string(),
        (if curseforge { CF_SORTS[m.index].0 } else { SORTS[m.index].0 }).to_string(),
        if curseforge { String::new() } else { CATEGORIES[m.cat].0.to_string() },
        m.compat,
        m.hits.len(),
        m.target.clone(),
    );
    let tx = m.tx.clone();
    h.spawn(move |h| {
        let instance = if target.is_empty() { None } else { h.app.load_instance(&target).ok() };
        let p = SearchParams { query: q, instance, compat, index, offset, category, curseforge };
        let res = h.app.search_mods(&p);
        let _ = tx.send(Msg::Search(tok, res));
        h.repaint();
    });
}

fn install(h: &Handle, m: &mut ModsState, hit: &Hit) {
    m.busy.insert(hit.id.clone());
    let (t, pid, title, tx) = (m.target.clone(), hit.id.clone(), hit.title.clone(), m.tx.clone());
    h.spawn(move |h| {
        let res = h.app.install_mod(&t, &pid);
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
        let list = h.app.list_mods(&t);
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

fn poll(cx: &mut Cx) {
    let m = &mut cx.st.mods;
    let mut reload = false;
    while let Ok(msg) = m.rx.try_recv() {
        match msg {
            Msg::Search(tok, res) => {
                if tok != m.tok {
                    continue;
                }
                m.loading = false;
                match res {
                    Ok((hits, total)) => {
                        m.hits.extend(hits);
                        m.total = total;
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
        cx.h.spawn(move |h| {
            std::thread::sleep(Duration::from_millis(400));
            let res = h.app.list_mods(&t);
            let _ = tx.send(Msg::Installed(t, res));
            h.repaint();
        });
    }
}

pub fn draw_mods(ui: &mut Ui, cx: &mut Cx, icons: &ImageCache) {
    poll(cx);
    let h = cx.h;
    let w = ui.available_width();
    let mods = modable(cx);
    let mut new_target: Option<String> = None;
    let mut pick_jar = false;
    page_header(ui, "Mods", "Browse Modrinth and CurseForge and install straight into an instance.");
    ui.horizontal(|ui| {
        ui.label(reg("Instance", 14.0).color(MUTED));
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
            if btn(ui, "Add .jar file", Kind::Ghost, true, egui::vec2(138.0, 40.0)).clicked() {
                pick_jar = true;
            }
        });
    });
    if let Some(t) = new_target {
        cx.st.mods.target = t;
        load_installed(h, &mut cx.st.mods);
        search(h, &mut cx.st.mods, true);
    }
    if pick_jar {
        let t = cx.st.mods.target.clone();
        h.spawn(move |h| {
            if let Some(files) = rfd::FileDialog::new().set_title("Add mods").add_filter("Mods", &["jar"]).pick_files() {
                add_jars(&h, &t, files);
            }
        });
    }
    ui.horizontal(|ui| {
        ui.selectable_value(&mut cx.st.mods.tab, Tab::Browse, med("Browse", 14.0));
        ui.selectable_value(&mut cx.st.mods.tab, Tab::Installed, med("Installed", 14.0));
    });
    if cx.st.mods.tab == Tab::Installed {
        draw_installed(ui, cx, icons, w);
        return;
    }

    // filters
    let mut do_search = false;
    {
        let m = &mut cx.st.mods;
        ui.horizontal(|ui| {
            ui.label(reg("Source", 14.0).color(MUTED));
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
            field(ui, &mut m.q, if m.cf { "Search all CurseForge mods…" } else { "Search all Modrinth mods…" }, qw);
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
                egui::ComboBox::from_id_salt("m-cat").width(170.0).selected_text(reg(CATEGORIES[m.cat].1, 14.0)).show_ui(ui, |ui| {
                    for (k, s) in CATEGORIES.iter().enumerate() {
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
        search(h, &mut cx.st.mods, true);
    }

    let m = &cx.st.mods;
    let (count, col) = if m.total > 0 {
        (format!("{} mods found", num_commas(m.total)), MUTED)
    } else if m.loading {
        ("Searching…".to_string(), MUTED)
    } else if !m.err.is_empty() {
        (m.err.clone(), DANGER)
    } else {
        ("No mods found".to_string(), MUTED)
    };
    ui.label(reg(count, 12.5).color(col));

    let mut to_install: Option<Hit> = None;
    let mut to_open: Option<String> = None;
    let mut more = false;
    let hits = m.hits.clone();
    let (target_set, keys, busy, loading, total) = (!m.target.is_empty(), m.keys.clone(), m.busy.clone(), m.loading, m.total);
    for hit in hits.iter() {
        hit_row(ui, icons, hit, w, target_set, keys.contains(&hit.id), busy.contains(&hit.id), &mut to_install, &mut to_open);
    }
    if (hits.len() as i64) < total {
        ui.vertical_centered(|ui| {
            if btn(ui, "Load more", Kind::Ghost, !loading, egui::vec2(140.0, 40.0)).clicked() {
                more = true;
            }
        });
    }
    ui.add_space(6.0);
    egui::Frame::none().stroke(Stroke::new(1.0_f32, DIALOG_LINE)).rounding(14.0).inner_margin(Margin::same(28.0)).show(ui, |ui| {
        ui.set_width(w - 58.0);
        ui.vertical_centered(|ui| {
            ui.label(reg("Downloaded a .jar somewhere else? Drop it here to add it to the selected instance", 14.0).color(MUTED));
        });
    });
    if let Some(hit) = to_install {
        install(h, &mut cx.st.mods, &hit);
    }
    if let Some(u) = to_open {
        if let Err(e) = util::open_allowed_url(&u) {
            h.toast(e.to_string(), true);
        }
    }
    if more {
        search(h, &mut cx.st.mods, false);
    }
}

#[allow(clippy::too_many_arguments)]
fn hit_row(
    ui: &mut Ui,
    icons: &ImageCache,
    hit: &Hit,
    w: f32,
    target_set: bool,
    has: bool,
    busy: bool,
    to_install: &mut Option<Hit>,
    to_open: &mut Option<String>,
) {
    egui::Frame::none()
        .fill(rgba(0x121127, 0.85))
        .rounding(16.0)
        .stroke(Stroke::new(1.0_f32, LINE))
        .inner_margin(Margin::same(16.0))
        .show(ui, |ui| {
            ui.set_width(w - 34.0);
            ui.horizontal_top(|ui| {
                draw_icon(ui, icons, &hit.icon);
                let body_w = w - 34.0 - 60.0 - 16.0 - 150.0 - 16.0;
                ui.vertical(|ui| {
                    ui.set_width(body_w.max(120.0));
                    ui.spacing_mut().item_spacing.y = 4.0;
                    ui.horizontal(|ui| {
                        ui.label(bold(fit(ui, &hit.title, font_bold(15.0), body_w - 120.0), 15.0));
                        ui.label(reg(format!("by {}", hit.author), 12.5).color(MUTED));
                    });
                    ui.label(reg(fit(ui, &hit.description, font_reg(13.0), body_w * 1.8), 13.0).color(MUTED));
                    ui.horizontal(|ui| {
                        let stats = if hit.follows > 0 {
                            format!("{} downloads   {} follows", num_short(hit.downloads), num_short(hit.follows))
                        } else {
                            format!("{} downloads", num_short(hit.downloads))
                        };
                        ui.label(reg(stats, 12.0).color(MUTED));
                        for c in hit.categories.iter().take(4) {
                            tag(ui, c, rgba(0xffffff, 0.07), MUTED);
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
                        let r = ui.add(egui::Label::new(reg(site, 12.0).color(ACCENT)).sense(Sense::click()));
                        if r.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                            *to_open = Some(hit.url());
                        }
                    }
                });
            });
        });
}

fn draw_icon(ui: &mut Ui, icons: &ImageCache, url: &str) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(60.0, 60.0), Sense::hover());
    ui.painter().rect_filled(rect, 14.0, PANEL2);
    if let Some(t) = icons.get_tex(url) {
        egui::Image::new((t.id(), egui::vec2(60.0, 60.0))).rounding(14.0).paint_at(ui, rect);
    }
}

fn draw_installed(ui: &mut Ui, cx: &mut Cx, icons: &ImageCache, w: f32) {
    let m = &cx.st.mods;
    if m.target.is_empty() {
        ui.label(reg("Pick a modded instance above to see its mods.", 12.5).color(MUTED));
        return;
    }
    if m.installed.is_empty() {
        ui.label(reg("No mods installed yet. Use Browse to add some, or “Add .jar file”.", 12.5).color(MUTED));
        return;
    }
    let target = m.target.clone();
    let list: Vec<ModEntry> = m.installed.clone();
    let mut remove: Option<ModEntry> = None;
    for e in list.iter() {
        egui::Frame::none()
            .fill(rgba(0x121127, 0.85))
            .rounding(16.0)
            .stroke(Stroke::new(1.0_f32, LINE))
            .inner_margin(Margin::same(16.0))
            .show(ui, |ui| {
                ui.set_width(w - 34.0);
                ui.horizontal(|ui| {
                    draw_icon(ui, icons, &e.icon_url);
                    ui.vertical(|ui| {
                        ui.horizontal(|ui| {
                            ui.label(bold(e.title.clone(), 15.0));
                            if !e.version.is_empty() {
                                ui.label(reg(e.version.clone(), 12.5).color(MUTED));
                            }
                        });
                        ui.horizontal(|ui| {
                            ui.label(reg(e.file.clone(), 12.0).color(MUTED));
                            if e.managed {
                                tag(ui, if e.source == "curseforge" { "CurseForge" } else { "Modrinth" }, rgba(0xffffff, 0.07), TEXT);
                            }
                            if e.dependency {
                                tag(ui, "dependency", rgba(0xffffff, 0.07), MUTED);
                            }
                            if !e.managed {
                                tag(ui, "added from a site or file", rgba(0xffffff, 0.07), MUTED);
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
            title: "Remove mod".into(),
            msg: format!("Remove {}?", e.title),
            ok: "Remove".into(),
            danger: true,
            action: ConfirmAction::RemoveMod(target, e.file),
        });
    }
    let _ = HashMap::<u8, u8>::new();
}
