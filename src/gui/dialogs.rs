//! Modal dialogs: create instance, instance options, confirmation.

use std::collections::HashSet;
use std::sync::mpsc::{channel, Receiver, Sender};

use eframe::egui::{self, Align2, Margin, Order, RichText, Sense, Ui};

use super::state::{Handle, Snap};
use super::theme::*;
use super::widgets::*;
use super::{Cx, View};
use crate::app::{InstView, Instance, LoaderVer};
use crate::util::Result;

pub const LOADERS: [(&str, &str, &str, bool); 6] = [
    ("vanilla", "Vanilla", "Plain Minecraft with no mods.", false),
    ("fabric", "Fabric", "Lightweight mod loader with a huge mod ecosystem.", false),
    ("quilt", "Quilt", "A Fabric-compatible mod loader.", false),
    ("forge", "Forge", "The classic mod loader. First launch installs it and can take a few minutes.", false),
    ("neoforge", "NeoForge", "Modern Forge fork for 1.20.2 and newer. First launch can take a few minutes.", false),
    (
        "stevenarella",
        "Stevenarella (Rust)",
        "A Minecraft-compatible client written in Rust (1.7.10 to 1.18.2). It joins servers only, and only offline-mode ones. Click Play to install and run it: the launcher sets up Rust and builds the client on first launch.",
        false,
    ),
];

pub fn loader_name(id: &str) -> String {
    if crate::bedrock::is_bedrock(id) {
        return "Bedrock".into();
    }
    for l in LOADERS.iter() {
        if l.0 == id {
            return l.1.to_string();
        }
    }
    id.to_string()
}

/* ------------------------------------------------------------------ */
/* Dialog frame                                                        */
/* ------------------------------------------------------------------ */

fn scrim(ctx: &egui::Context) {
    egui::Area::new(egui::Id::new("scrim"))
        .order(Order::Middle)
        .fixed_pos(egui::Pos2::ZERO)
        .interactable(true)
        .show(ctx, |ui| {
            let r = ctx.screen_rect();
            ui.allocate_rect(r, Sense::click_and_drag());
            ui.painter().rect_filled(r, 0.0, alpha(FIELD_BG(), 0.72));
        });
}

pub fn dialog(ctx: &egui::Context, id: &str, width: f32, add: impl FnOnce(&mut Ui)) {
    scrim(ctx);
    let w = width.min(ctx.screen_rect().width() - 32.0);
    let max_h = (ctx.screen_rect().height() - 90.0).max(200.0);
    egui::Window::new(id)
        .title_bar(false)
        .collapsible(false)
        .resizable(false)
        .order(Order::Foreground)
        .anchor(Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
        .frame(
            egui::Frame::window(&ctx.style())
                .fill(PANEL())
                .inner_margin(Margin::same(26.0)),
        )
        .show(ctx, |ui| {
            egui::ScrollArea::vertical().max_height(max_h).auto_shrink([true, true]).show(ui, |ui| {
                ui.set_width(w - 52.0);
                add(ui);
            });
        });
}

fn escape(ctx: &egui::Context) -> bool {
    ctx.input(|i| i.key_pressed(egui::Key::Escape))
}

/* ------------------------------------------------------------------ */
/* Create instance                                                     */
/* ------------------------------------------------------------------ */

pub enum CreateMsg {
    Games(u64, Result<Option<Vec<String>>>),
    Lv(u64, Result<Vec<LoaderVer>>),
    Done(Result<Instance>),
    /// Does the account own Bedrock Edition?
    Bedrock(Result<bool>),
}

pub struct CreateState {
    name: String,
    search: String,
    loader: String,
    mc: String,
    snapshots: bool,
    mem: i64,
    server: String,
    allowed: Option<HashSet<String>>,
    gtok: u64,
    ltok: u64,
    lv: Vec<LoaderVer>,
    lv_sel: usize,
    lv_loading: bool,
    status: String,
    submitting: bool,
    tx: Sender<CreateMsg>,
    rx: Receiver<CreateMsg>,
    /// Set when the game is for a Developer-menu project: (project id, project name).
    project: Option<(String, String)>,
    /// Offer the Bedrock edition: Windows or Linux, and the account owns it.
    bedrock: bool,
    /// Why the ownership check failed, if it did.
    bedrock_err: String,
}

impl CreateState {
    /// The same dialog, creating the game for a developer project (every loader and version).
    pub fn for_project(h: &Handle, snap: &Snap, pid: &str, pname: &str) -> CreateState {
        let mut c = CreateState::new(h, snap);
        c.project = Some((pid.to_string(), pname.to_string()));
        c.name = format!("Dev: {}", pname);
        c
    }

    pub fn new(h: &Handle, snap: &Snap) -> CreateState {
        let (tx, rx) = channel();
        let mem = snap.settings.default_memory_mb;
        let mut c = CreateState {
            name: String::new(),
            search: String::new(),
            loader: "vanilla".into(),
            mc: String::new(),
            snapshots: false,
            mem,
            server: String::new(),
            allowed: None,
            gtok: 0,
            ltok: 0,
            lv: Vec::new(),
            lv_sel: 0,
            lv_loading: false,
            status: String::new(),
            submitting: false,
            tx,
            rx,
            project: None,
            bedrock: false,
            bedrock_err: String::new(),
        };
        if crate::bedrock::supported() {
            let tx = c.tx.clone();
            h.spawn(move |h| {
                let _ = tx.send(CreateMsg::Bedrock(h.app.owns_bedrock()));
                h.repaint();
            });
        }
        c.pick_loader(h, "vanilla", &snap.versions);
        if snap.versions.is_empty() && !snap.ver_err.is_empty() {
            h.load_versions();
        }
        c
    }

    fn visible(&self, versions: &[(String, String)]) -> Vec<(String, String)> {
        let q = self.search.trim().to_lowercase();
        versions
            .iter()
            .filter(|(id, kind)| {
                (self.snapshots || kind == "release")
                    && self.allowed.as_ref().map(|a| a.contains(id)).unwrap_or(true)
                    && (q.is_empty() || id.to_lowercase().contains(&q))
            })
            .cloned()
            .collect()
    }

    fn pick_loader(&mut self, h: &Handle, id: &str, versions: &[(String, String)]) {
        self.loader = id.to_string();
        self.gtok += 1;
        let tok = self.gtok;
        self.status.clear();
        self.allowed = None;
        if id != "vanilla" {
            let tx = self.tx.clone();
            let id = id.to_string();
            h.spawn(move |h| {
                let res = h.app.loader_games(&id);
                let _ = tx.send(CreateMsg::Games(tok, res));
                h.repaint();
            });
            return;
        }
        self.after_pick(h, versions);
    }

    /// Keep the chosen version if it still fits, else pick the newest release.
    fn after_pick(&mut self, h: &Handle, versions: &[(String, String)]) {
        let vis = self.visible(versions);
        let keep = vis.iter().find(|v| v.0 == self.mc).map(|v| v.0.clone());
        let fb = vis
            .iter()
            .find(|v| v.1 == "release")
            .map(|v| v.0.clone())
            .or_else(|| vis.first().map(|v| v.0.clone()));
        match keep.or(fb) {
            Some(id) => self.pick_version(h, &id),
            None => {
                self.mc.clear();
                self.load_lv(h);
            }
        }
    }

    fn pick_version(&mut self, h: &Handle, id: &str) {
        self.mc = id.to_string();
        self.load_lv(h);
    }

    fn load_lv(&mut self, h: &Handle) {
        self.ltok += 1;
        let tok = self.ltok;
        self.lv.clear();
        self.lv_sel = 0;
        if self.loader == "vanilla" || self.mc.is_empty() {
            return;
        }
        self.lv_loading = true;
        let (loader, mc, tx) = (self.loader.clone(), self.mc.clone(), self.tx.clone());
        h.spawn(move |h| {
            let res = h.app.loader_versions(&loader, &mc);
            let _ = tx.send(CreateMsg::Lv(tok, res));
            h.repaint();
        });
    }

    fn pick_bedrock(&mut self) {
        self.loader = crate::bedrock::LOADER.into();
        // answers still on their way belong to the Java choice
        self.gtok += 1;
        self.ltok += 1;
        self.mc.clear();
        self.lv.clear();
        self.lv_loading = false;
        self.status.clear();
    }

    /// Handle finished background work. Returns true when the dialog should close.
    fn poll(&mut self, h: &Handle, versions: &[(String, String)]) -> bool {
        let mut close = false;
        while let Ok(m) = self.rx.try_recv() {
            match m {
                CreateMsg::Bedrock(Ok(owns)) => self.bedrock = owns,
                CreateMsg::Bedrock(Err(e)) => self.bedrock_err = e.to_string(),
                CreateMsg::Games(tok, res) => {
                    if tok != self.gtok {
                        continue;
                    }
                    match res {
                        Ok(Some(v)) => self.allowed = Some(v.into_iter().collect()),
                        Ok(None) => self.allowed = None,
                        Err(_) => {
                            self.status = "Could not load supported versions. Check your internet connection.".into()
                        }
                    }
                    self.after_pick(h, versions);
                }
                CreateMsg::Lv(tok, res) => {
                    if tok != self.ltok {
                        continue;
                    }
                    self.lv_loading = false;
                    match res {
                        Ok(list) => {
                            if list.is_empty() {
                                self.status = format!(
                                    "{} is not available for {}. Pick another version.",
                                    loader_name(&self.loader),
                                    self.mc
                                );
                            } else {
                                self.status.clear();
                                self.lv_sel = list.iter().position(|l| l.recommended).unwrap_or(0);
                            }
                            self.lv = list;
                        }
                        Err(_) => {
                            self.status = "Could not load loader versions. Check your internet connection.".into()
                        }
                    }
                }
                CreateMsg::Done(res) => match res {
                    Err(e) => {
                        self.submitting = false;
                        h.toast(e.to_string(), true);
                    }
                    Ok(inst) => {
                        let from = if crate::bedrock::is_bedrock(&inst.loader) { "setting up Bedrock" } else { "downloading game files" };
                        h.toast(format!("Creating \"{}\"… {}.", inst.name, from), false);
                        close = true;
                    }
                },
            }
        }
        close
    }
}

pub fn draw_create(cx: &mut Cx) {
    let Some(mut c) = cx.st.create.take() else { return };
    let (h, snap, ctx) = (cx.h, cx.snap, cx.ctx);
    let mut close = c.poll(h, &snap.versions);
    if escape(ctx) {
        close = true;
    }
    let vis = c.visible(&snap.versions);
    let mut picked_version: Option<String> = None;
    let mut picked_loader: Option<String> = None;
    let mut submit = false;
    let mut picked_edition: Option<bool> = None;
    let mut cancel = false;
    let mut snap_changed = false;
    let mut search_changed = false;

    dialog(ctx, "create-dialog", 580.0, |ui| {
        let w = ui.available_width();
        match &c.project {
            Some((_, pname)) => {
                ui.label(bold(format!("Game for \u{201c}{}\u{201d}", pname), 20.0));
                hint(ui, "Pick any Minecraft version and loader. This game is only used by this project, and stays out of your Library.");
            }
            None => {
                ui.label(bold("Create instance", 20.0));
                label(ui, "Name");
                let mut name = std::mem::take(&mut c.name);
                field(ui, &mut name, "My survival world", w);
                clip(&mut name, 60);
                c.name = name;
            }
        }
        let bed = crate::bedrock::is_bedrock(&c.loader);
        // its own section, apart from the Java loaders, and never for developer projects
        if c.bedrock && c.project.is_none() {
            label(ui, "Edition");
            ui.horizontal(|ui| {
                for (is_bed, title) in [(false, "Java Edition"), (true, "Bedrock Edition")] {
                    let on = bed == is_bed;
                    if btn(ui, title, if on { Kind::Primary } else { Kind::Ghost }, true, egui::vec2(160.0, 38.0)).clicked() && !on {
                        picked_edition = Some(is_bed);
                    }
                }
            });
        }
        if !c.bedrock_err.is_empty() && c.project.is_none() {
            hint(ui, &format!("Bedrock Edition is hidden because the ownership check failed: {} Reopen this window to try again.", c.bedrock_err));
        }
        if bed {
            hint(ui, if cfg!(windows) {
                "The latest Minecraft for Windows, installed and updated by the Microsoft Store. Sign in to the Store with the account that owns it. Mods can't be added."
            } else {
                "Runs the Android version through mcpelauncher. The first time, sign in with a Google account that has bought Minecraft on Google Play (a separate purchase from the Microsoft one). Mods can't be added."
            });
        } else {
            label(ui, "Loader");
            ui.horizontal_wrapped(|ui| {
                for (id, title, _, off) in LOADERS.iter() {
                    let on = c.loader == *id;
                    let b = egui::Button::new(med(*title, 13.5).color(if on { TEXT() } else { MUTED() }))
                        .fill(if on { alpha(VIOLET(), 0.2) } else { overlay(0.04) })
                        .stroke(egui::Stroke::new(if on { 1.5_f32 } else { 1.0_f32 }, if on { VIOLET() } else { LINE() }))
                        .rounding(18.0)
                        .min_size(egui::vec2(0.0, 34.0));
                    if ui.add_enabled(!*off, b).clicked() && !on {
                        picked_loader = Some(id.to_string());
                    }
                }
            });
            for (id, _, hint_text, _) in LOADERS.iter() {
                if c.loader == *id {
                    hint(ui, hint_text);
                }
            }
            if c.loader == crate::rustclient::LOADER {
                label(ui, "Server to join (optional)");
                field(ui, &mut c.server, "e.g. play.example.com:25565", w);
                hint(ui, "Press Play and the launcher sets everything up (it builds the client once, a few minutes). Without a server, Stevenarella opens its own login screen, which cannot sign in with Microsoft.");
            }
            label(ui, "Game version");
            let sel_text = if c.mc.is_empty() {
                if snap.versions.is_empty() { "Loading versions…".to_string() } else { "Choose a version".to_string() }
            } else {
                c.mc.clone()
            };
            // the closed box shows the chosen version; clicking it opens the list below it
            let (box_r, box_resp) = ui.allocate_exact_size(egui::vec2(w, 38.0), egui::Sense::click());
            let pop_id = egui::Id::new("mc-version-popup");
            {
                let open = ui.memory(|m| m.is_popup_open(pop_id));
                let hot = box_resp.hovered() || open;
                let p = ui.painter();
                p.rect_filled(box_r, 12.0, FIELD_BG());
                p.rect_stroke(box_r, 12.0, egui::Stroke::new(1.0_f32, if open { VIOLET() } else if hot { line_hot() } else { LINE() }));
                p.text(egui::pos2(box_r.left() + 14.0, box_r.center().y), egui::Align2::LEFT_CENTER, &sel_text, font_med(14.5), TEXT());
                let c = egui::pos2(box_r.right() - 20.0, box_r.center().y);
                let d = if open { -1.0 } else { 1.0 };
                let st = egui::Stroke::new(1.8_f32, if hot { TEXT() } else { MUTED() });
                p.line_segment([c + egui::vec2(-5.0, -2.5 * d), c + egui::vec2(0.0, 2.5 * d)], st);
                p.line_segment([c + egui::vec2(0.0, 2.5 * d), c + egui::vec2(5.0, -2.5 * d)], st);
            }
            if box_resp.clone().on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                ui.memory_mut(|m| m.toggle_popup(pop_id));
            }
            // open upwards when there is no room below
            let side = if box_r.bottom() + 340.0 > ctx.screen_rect().bottom() { egui::AboveOrBelow::Above } else { egui::AboveOrBelow::Below };
            egui::popup::popup_above_or_below_widget(ui, pop_id, &box_resp, side, egui::PopupCloseBehavior::CloseOnClickOutside, |ui| {
                    ui.set_min_width(w - 20.0);
                    ui.horizontal(|ui| {
                        let old = c.search.clone();
                        let mut s = std::mem::take(&mut c.search);
                        field(ui, &mut s, "Search versions…", w - 150.0);
                        c.search = s;
                        if old != c.search {
                            search_changed = true;
                        }
                        let o = c.snapshots;
                        ui.checkbox(&mut c.snapshots, reg("Snapshots", 13.5));
                        if o != c.snapshots {
                            snap_changed = true;
                        }
                    });
                    ui.add_space(4.0);
                    egui::ScrollArea::vertical().id_salt("vlist").max_height(230.0).show(ui, |ui| {
                        if vis.is_empty() {
                            let msg = if snap.versions.is_empty() {
                                if snap.ver_err.is_empty() {
                                    "Loading versions…".to_string()
                                } else {
                                    snap.ver_err.clone()
                                }
                            } else {
                                "No matching versions".to_string()
                            };
                            ui.label(reg(msg, 13.0).color(MUTED()));
                        }
                        for (id, kind) in vis.iter().take(500) {
                            let on = *id == c.mc;
                            let text = if kind == "release" {
                                reg(id.clone(), 14.0)
                            } else {
                                reg(format!("{}    {}", id, kind.trim_start_matches("old_")), 14.0)
                            };
                            let r = ui.with_layout(egui::Layout::top_down_justified(egui::Align::LEFT), |ui| ui.selectable_label(on, text)).inner;
                            if r.clicked() {
                                if !on {
                                    picked_version = Some(id.clone());
                                }
                                ui.memory_mut(|m| m.close_popup());
                            }
                        }
                    });
            });
            if c.loader != "vanilla" {
                label(ui, "Loader version");
                let sel_text = if c.lv_loading {
                    "Loading…".to_string()
                } else if c.lv.is_empty() {
                    "None available".to_string()
                } else {
                    let l = &c.lv[c.lv_sel.min(c.lv.len() - 1)];
                    if l.recommended {
                        format!("{} (recommended)", l.label)
                    } else {
                        l.label.clone()
                    }
                };
                egui::ComboBox::from_id_salt("lv-combo").width(w).selected_text(reg(sel_text, 14.0)).show_ui(ui, |ui| {
                    let items: Vec<(usize, String)> = c
                        .lv
                        .iter()
                        .enumerate()
                        .map(|(i, l)| (i, if l.recommended { format!("{} (recommended)", l.label) } else { l.label.clone() }))
                        .collect();
                    for (i, t) in items {
                        ui.selectable_value(&mut c.lv_sel, i, t);
                    }
                });
            }
            label(ui, "Memory");
            memory_picker(ui, &mut c.mem, w);
        }
        if !c.status.is_empty() {
            ui.label(reg(c.status.clone(), 12.5).color(MUTED()));
        }
        let java_ready = !c.mc.is_empty() && (c.loader == "vanilla" || !c.lv.is_empty());
        let can = !c.submitting && (crate::bedrock::is_bedrock(&c.loader) || java_ready);
        ui.horizontal(|ui| {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if btn(ui, "Create", Kind::Primary, can, egui::vec2(100.0, 42.0)).clicked() {
                    submit = true;
                }
                if btn(ui, "Cancel", Kind::Ghost, true, egui::vec2(110.0, 42.0)).clicked() {
                    cancel = true;
                }
            });
        });
    });

    match picked_edition {
        Some(true) => c.pick_bedrock(),
        Some(false) => c.pick_loader(h, "vanilla", &snap.versions),
        None => {}
    }
    if let Some(l) = picked_loader {
        c.pick_loader(h, &l, &snap.versions);
    }
    if let Some(v) = picked_version {
        c.pick_version(h, &v);
    }
    if snap_changed || search_changed {
        // keep the chosen version if it is still listed; otherwise pick another
        c.after_pick(h, &snap.versions);
    }
    if submit {
        c.submitting = true;
        let (name, mc, loader, mem) = (c.name.clone(), c.mc.clone(), c.loader.clone(), c.mem);
        let lvid = if loader != "vanilla" && !c.lv.is_empty() { c.lv[c.lv_sel.min(c.lv.len() - 1)].id.clone() } else { String::new() };
        let tx = c.tx.clone();
        let server = if loader == crate::rustclient::LOADER { c.server.trim().to_string() } else { String::new() };
        let project = c.project.as_ref().map(|(id, _)| id.clone());
        h.spawn(move |h| {
            let mut res = h.app.create_instance(&name, &mc, &loader, &lvid, mem);
            if let (Ok(inst), Some(pid)) = (&res, &project) {
                if let Err(e) = h.app.dev_attach_instance(pid, &inst.id) {
                    h.toast(e.to_string(), true);
                }
            }
            if let Ok(inst) = &mut res {
                if !server.is_empty() {
                    if let Err(e) = h.app.set_server(&inst.id, &server) {
                        h.toast(e.to_string(), true);
                    }
                }
            }
            let _ = tx.send(CreateMsg::Done(res));
            h.refresh();
        });
    }
    if cancel {
        close = true;
    }
    if !close {
        cx.st.create = Some(c);
    }
}

/* ------------------------------------------------------------------ */
/* Instance options                                                    */
/* ------------------------------------------------------------------ */

/// What the Updates part of the Options dialog knows (filled in by background checks).
#[derive(Default, Clone)]
struct UpdUi {
    busy: bool,
    checked: bool,
    mods: Vec<crate::mods::ModUpdate>,
    /// The loader version offered (id, label), when it differs from the one in use.
    loader: Option<(String, String)>,
    err: String,
}

pub struct EditState {
    upd: std::sync::Arc<std::sync::Mutex<UpdUi>>,
    auto: bool,
    modded: bool,
    has_loader: bool,
    client: bool,
    loader_name: String,
    loader_version: String,
    id: String,
    name: String,
    jvm: String,
    w: String,
    h: String,
    mem: i64,
    full: bool,
    rust: bool,
    server: String,
    worlds: bool,
}

impl EditState {
    pub fn new(i: &InstView) -> EditState {
        EditState {
            upd: Default::default(),
            auto: !i.inst.auto_update_off,
            modded: crate::mods::is_modded(&i.inst.loader),
            has_loader: i.inst.loader != "vanilla" && !i.inst.loader.is_empty() && !crate::rustclient::is_rust_client(&i.inst.loader),
            client: crate::blitzclient::is_client_instance(&i.inst),
            loader_name: i.inst.loader.clone(),
            loader_version: i.inst.loader_version.clone(),
            id: i.inst.id.clone(),
            name: i.inst.name.clone(),
            jvm: i.inst.jvm_args.clone(),
            w: if i.inst.width > 0 { i.inst.width.to_string() } else { String::new() },
            h: if i.inst.height > 0 { i.inst.height.to_string() } else { String::new() },
            mem: i.inst.memory_mb,
            full: i.inst.fullscreen,
            rust: i.inst.loader == crate::rustclient::LOADER,
            server: i.inst.server.clone(),
            worlds: false,
        }
    }
}

fn updates_section(ui: &mut Ui, e: &mut EditState, w: f32, check: &mut bool, update_mods_now: &mut bool, update_loader: &mut bool, auto_flip: &mut bool) {
    label(ui, "Updates");
    if e.client {
        hint(ui, "The Blitz Client is kept up to date from the client-mods folder, so there is nothing to set here.");
        return;
    }
    if !e.modded && !e.has_loader {
        hint(ui, "This instance has no mod loader and no mods, so there is nothing to update. Pick a loader when you make an instance to use mods.");
        return;
    }
    if e.modded {
        if switch(ui, &mut e.auto, "Update mods automatically when I press Play") {
            *auto_flip = true;
        }
        hint(ui, "Mods you installed with Blitz move to the version offered for this game version (the game version itself never changes). Mods you added by hand are left alone.");
    }
    let u = e.upd.lock().unwrap().clone();
    ui.horizontal(|ui| {
        if btn(ui, if u.busy { "Working…" } else { "Check for updates" }, Kind::Ghost, !u.busy, egui::vec2(180.0, 38.0)).clicked() {
            *check = true;
        }
        if u.checked && !u.busy && u.err.is_empty() && u.mods.is_empty() && u.loader.is_none() {
            ui.label(reg("Everything is up to date.", 13.5).color(GREEN()));
        }
    });
    if !u.err.is_empty() {
        ui.label(reg(u.err.clone(), 13.0).color(DANGER()));
    }
    if !u.mods.is_empty() {
        ui.label(med(format!("{} mod update{} available", u.mods.len(), if u.mods.len() == 1 { "" } else { "s" }), 14.0));
        egui::ScrollArea::vertical().max_height(140.0).id_salt("mod-updates").show(ui, |ui| {
            for m in &u.mods {
                let to = fit(ui, &format!("{}   {}  →  {}", m.title, if m.from.is_empty() { "?" } else { &m.from }, m.to), font_reg(13.0), w - 20.0);
                ui.label(reg(to, 13.0).color(soft_text()));
            }
        });
        if btn(ui, "Update all", Kind::Primary, !u.busy, egui::vec2(150.0, 38.0)).clicked() {
            *update_mods_now = true;
        }
    }
    if let Some((_, label_text)) = &u.loader {
        ui.horizontal(|ui| {
            ui.label(reg(format!("{} {}  →  {}", e.loader_name, e.loader_version, label_text), 13.5).color(soft_text()));
            if btn_small(ui, "Update loader", Kind::Ghost, !u.busy, egui::vec2(130.0, 30.0)).clicked() {
                *update_loader = true;
            }
        });
    }
    ui.add_space(4.0);
}

pub fn draw_edit(cx: &mut Cx) {
    let Some(mut e) = cx.st.edit.take() else { return };
    let (h, ctx) = (cx.h, cx.ctx);
    let mut close = escape(ctx);
    let mut save = false;
    let mut export_it = false;
    let (mut check, mut update_mods_now, mut update_loader, mut auto_flip) = (false, false, false, false);
    dialog(ctx, "edit-dialog", 580.0, |ui| {
        let w = ui.available_width();
        ui.label(bold("Instance options", 20.0));
        label(ui, "Name");
        field(ui, &mut e.name, "", w);
        clip(&mut e.name, 60);
        label(ui, "Memory");
        memory_picker(ui, &mut e.mem, w);
        if e.rust {
            label(ui, "Server to join");
            field(ui, &mut e.server, "e.g. play.example.com:25565", w);
            hint(ui, "Stevenarella can only join offline-mode servers. Leave empty for its own login screen.");
        } else {
            label(ui, "Extra Java options (optional)");
            field(ui, &mut e.jvm, "e.g. -XX:+UseG1GC", w);
        }
        label(ui, "Game window");
        ui.horizontal(|ui| {
            let fw = (w - 170.0) / 2.0;
            num_field(ui, &mut e.w, "Width", fw);
            ui.label(reg("×", 14.0).color(MUTED()));
            num_field(ui, &mut e.h, "Height", fw);
            ui.checkbox(&mut e.full, reg("Fullscreen", 13.5));
        });
        hint(ui, "Leave width and height empty for the game's default size.");
        updates_section(ui, &mut e, w, &mut check, &mut update_mods_now, &mut update_loader, &mut auto_flip);
        label(ui, "Share this instance");
        ui.horizontal(|ui| {
            if btn(ui, "Export to a file", Kind::Ghost, true, egui::vec2(170.0, 38.0)).clicked() {
                export_it = true;
            }
            ui.checkbox(&mut e.worlds, reg("Include worlds (can be large)", 13.5));
        });
        hint(ui, "Saves the version, loader, mods and settings as one zip you can send to someone, or load again with Import instance in the Library.");
        ui.horizontal(|ui| {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if btn(ui, "Save", Kind::Primary, true, egui::vec2(100.0, 42.0)).clicked() {
                    save = true;
                }
                if btn(ui, "Cancel", Kind::Ghost, true, egui::vec2(110.0, 42.0)).clicked() {
                    close = true;
                }
            });
        });
    });
    if auto_flip {
        let (id, on) = (e.id.clone(), e.auto);
        h.spawn(move |h| {
            h.report(h.app.set_auto_update(&id, on), if on { "Mods will update automatically" } else { "Automatic updates are off" });
            h.refresh();
        });
    }
    if check {
        let (id, upd, modded, has_loader, cur) = (e.id.clone(), e.upd.clone(), e.modded, e.has_loader, e.loader_version.clone());
        {
            let mut u = upd.lock().unwrap();
            u.busy = true;
            u.err.clear();
        }
        h.spawn(move |h| {
            let mods = if modded { h.app.check_mod_updates(&id) } else { Ok(Vec::new()) };
            let loader = if has_loader { h.app.newer_loader(&id) } else { Ok(None) };
            let mut u = upd.lock().unwrap();
            u.busy = false;
            u.checked = true;
            u.loader = None;
            match mods {
                Ok(m) => u.mods = m,
                Err(e) => {
                    u.mods.clear();
                    u.err = e.to_string();
                }
            }
            match loader {
                Ok(Some(l)) if l.id != cur => u.loader = Some((l.id.clone(), l.label.clone())),
                Ok(_) => {}
                Err(_) => {
                    if u.err.is_empty() {
                        u.err = "Could not check for a newer loader. Is the computer online?".into();
                    }
                }
            }
            h.repaint();
        });
    }
    if update_mods_now {
        let (id, upd) = (e.id.clone(), e.upd.clone());
        let only: Vec<String> = upd.lock().unwrap().mods.iter().map(|m| m.project_id.clone()).collect();
        upd.lock().unwrap().busy = true;
        h.spawn(move |h| {
            match h.app.update_mods(&id, &only) {
                Ok(r) => {
                    let msg = if r.updated.is_empty() { "Nothing needed updating".to_string() } else { format!("Updated {} mod{}", r.updated.len(), if r.updated.len() == 1 { "" } else { "s" }) };
                    h.toast(msg, false);
                    for f in &r.failed {
                        h.toast(format!("Could not update {}", f), true);
                    }
                    let mut u = upd.lock().unwrap();
                    u.mods.retain(|m| r.failed.iter().any(|f| f.starts_with(&m.title)));
                }
                Err(e) => h.toast(e.to_string(), true),
            }
            upd.lock().unwrap().busy = false;
            h.refresh();
            h.repaint();
        });
    }
    if update_loader {
        let (id, upd) = (e.id.clone(), e.upd.clone());
        let target = upd.lock().unwrap().loader.clone();
        if let Some((v, _)) = target {
            h.spawn(move |h| {
                match h.app.set_loader_version(&id, &v) {
                    Ok(()) => {
                        h.toast("Loader updated. Its files are fetched the next time you press Install or Play.", false);
                        upd.lock().unwrap().loader = None;
                    }
                    Err(e) => h.toast(e.to_string(), true),
                }
                h.refresh();
                h.repaint();
            });
        }
    }
    if export_it {
        let (id, worlds) = (e.id.clone(), e.worlds);
        let file: String = e.name.chars().map(|c| if c.is_alphanumeric() { c } else { '-' }).collect();
        h.spawn(move |h| {
            let pick = rfd::FileDialog::new()
                .set_title("Export this instance")
                .set_file_name(format!("{}.zip", file.trim_matches('-')))
                .add_filter("Blitz instance", &["zip"])
                .save_file();
            if let Some(path) = pick {
                h.toast("Exporting…", false);
                match h.app.export_instance(&id, &path, worlds) {
                    Ok(_) => h.toast("Exported. Anyone can add it with Import instance.", false),
                    Err(e) => h.toast(e.to_string(), true),
                }
            }
            h.repaint();
        });
    }
    if save {
        let id = e.id.clone();
        let (name, mem, jvm) = (e.name.clone(), e.mem, e.jvm.clone());
        let (w, hh, full) = (e.w.parse::<i64>().unwrap_or(0), e.h.parse::<i64>().unwrap_or(0), e.full);
        let server = if e.rust { Some(e.server.clone()) } else { None };
        h.spawn(move |h| {
            let mut res = h.app.update_instance(&id, &name, mem, &jvm, w, hh, full).map(|_| ());
            if let (Ok(()), Some(s)) = (&res, &server) {
                res = h.app.set_server(&id, s);
            }
            h.report(res, "Saved");
            h.refresh();
        });
        close = true;
    }
    if !close {
        cx.st.edit = Some(e);
    }
}

/* ------------------------------------------------------------------ */
/* Confirmation                                                        */
/* ------------------------------------------------------------------ */

#[derive(Clone)]
pub enum ConfirmAction {
    DeleteInstance(String),
    ResetSkin,
    ChangeName(String),
    RemoveMod(String, String),
    RemovePack(String, String),
    Wipe(String),
    ImportInstance,
}

pub struct ConfirmDlg {
    pub title: String,
    pub msg: String,
    pub ok: String,
    pub danger: bool,
    pub action: ConfirmAction,
}

pub fn draw_confirm(cx: &mut Cx) {
    let Some(d) = cx.st.confirm.take() else { return };
    let ctx = cx.ctx;
    let mut close = escape(ctx);
    let mut ok = false;
    dialog(ctx, "confirm-dialog", 440.0, |ui| {
        ui.label(bold(d.title.clone(), 19.0));
        ui.label(RichText::new(d.msg.clone()).size(14.0).color(MUTED()));
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let kind = if d.danger { Kind::Stop } else { Kind::Primary };
                if btn(ui, &d.ok, kind, true, egui::vec2(130.0, 42.0)).clicked() {
                    ok = true;
                }
                if btn(ui, "Cancel", Kind::Ghost, true, egui::vec2(110.0, 42.0)).clicked() {
                    close = true;
                }
            });
        });
    });
    if ok {
        run_confirm(cx, d.action.clone());
        return;
    }
    if !close {
        cx.st.confirm = Some(d);
    }
}

fn run_confirm(cx: &mut Cx, a: ConfirmAction) {
    let h = cx.h;
    match a {
        ConfirmAction::DeleteInstance(id) => h.act(move |app| app.delete_instance(&id)),
        ConfirmAction::ResetSkin => h.profile_job("Skin reset", |app| app.reset_skin()),
        ConfirmAction::ChangeName(name) => {
            h.profile_job("Name changed", move |app| app.change_name(&name));
            cx.st.acct.name.clear();
            cx.st.acct.name_info.clear();
        }
        ConfirmAction::RemoveMod(inst, file) => {
            h.spawn(move |h| {
                if let Err(e) = h.app.remove_mod(&inst, &file) {
                    h.toast(e.to_string(), true);
                }
                h.repaint();
            });
            cx.st.mods.installed_dirty = true;
        }
        ConfirmAction::RemovePack(inst, file) => {
            h.spawn(move |h| {
                if let Err(e) = h.app.remove_rpack(&inst, &file) {
                    h.toast(e.to_string(), true);
                }
                h.repaint();
            });
            cx.st.pack_mods.installed_dirty = true;
        }
        ConfirmAction::ImportInstance => {
            h.spawn(move |h| {
                let pick = rfd::FileDialog::new().set_title("Import an instance").add_filter("Blitz instance", &["zip"]).pick_file();
                if let Some(path) = pick {
                    h.toast("Importing…", false);
                    match h.app.import_instance(&path) {
                        Ok(inst) => h.toast(format!("Imported \u{201c}{}\u{201d}. Press Install to finish setting it up.", inst.name), false),
                        Err(e) => h.toast(e.to_string(), true),
                    }
                    h.refresh();
                }
                h.repaint();
            });
        }
        ConfirmAction::Wipe(mode) => {
            h.spawn(move |h| match h.app.erase_all(mode == "uninstall") {
                Ok(()) => {
                    let msg = if mode == "uninstall" { "Blitz has been uninstalled" } else { "All Blitz data was erased" };
                    h.sh.lock().unwrap().gone = Some(msg.to_string());
                    h.repaint();
                }
                Err(e) => h.toast(e.to_string(), true),
            });
        }
    }
    let _ = View::Library;
}
