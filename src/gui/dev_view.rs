//! The Developer menu: projects (mods, resource packs, data packs), each with its own game,
//! live updates when you save, and a one-click restart that drops you back where you were.
//! Laid out like the Texture Packs window: a grid of project cards that opens a workspace.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use eframe::egui::{self, vec2, Color32, Margin, Sense, Stroke, Ui};

use super::dialogs::{dialog, loader_name, CreateState};
use super::theme::*;
use super::widgets::*;
use super::{Cx, View};
use crate::app::InstView;
use crate::devtools::{Kind, Phase, Project, RtView};

#[derive(Clone, Copy, PartialEq)]
enum PickFor {
    New,
    Edit,
}

pub struct NewProject {
    name: String,
    path: String,
    kind: Kind,
}

enum Dlg {
    None,
    New(NewProject),
    Remove { id: String, name: String, with_game: bool },
}

/// The text boxes of the open project's settings.
struct Edit {
    id: String,
    name: String,
    path: String,
    build: bool,
    cmd: String,
    jar: String,
    watch: String,
    world: String,
}

impl Edit {
    fn from(p: &Project) -> Edit {
        Edit {
            id: p.id.clone(),
            name: p.name.clone(),
            path: p.path.clone(),
            build: p.build,
            cmd: p.build_cmd.clone(),
            jar: p.jar_glob.clone(),
            watch: p.watch.join(", "),
            world: p.world.clone(),
        }
    }

    fn apply(&self, base: &Project) -> Project {
        let mut p = base.clone();
        p.name = self.name.trim().chars().take(60).collect();
        p.path = self.path.trim().to_string();
        p.build = self.build;
        p.build_cmd = self.cmd.trim().to_string();
        p.jar_glob = self.jar.trim().to_string();
        p.watch = self.watch.split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect();
        p.world = self.world.trim().to_string();
        p
    }
}

pub struct DevState {
    sel: Option<String>,
    dlg: Dlg,
    edit: Option<Edit>,
    pick: Arc<Mutex<Option<(PickFor, PathBuf)>>>,
}

impl DevState {
    pub fn new() -> DevState {
        DevState { sel: None, dlg: Dlg::None, edit: None, pick: Arc::new(Mutex::new(None)) }
    }
}

#[derive(Default)]
struct Acts {
    back: bool,
    launch: bool,
    stop: bool,
    restart: bool,
    build: bool,
    choose_game: bool,
    log: bool,
    folder: bool,
    save: bool,
    remove: bool,
    auto: Option<bool>,
    browse: bool,
}

pub fn draw_dev(ui: &mut Ui, cx: &mut Cx) {
    // a folder chosen in the system dialog
    let picked = cx.st.dev.pick.lock().unwrap().take();
    if let Some((target, path)) = picked {
        let s = path.to_string_lossy().to_string();
        match (target, &mut cx.st.dev.dlg) {
            (PickFor::New, Dlg::New(n)) => {
                if n.name.trim().is_empty() {
                    n.name = path.file_name().map(|f| f.to_string_lossy().to_string()).unwrap_or_default();
                }
                n.path = s;
            }
            (PickFor::Edit, _) => {
                if let Some(e) = &mut cx.st.dev.edit {
                    e.path = s;
                }
            }
            _ => {}
        }
    }
    let project = cx.st.dev.sel.as_ref().and_then(|id| cx.h.app.dev.get(id));
    match project {
        Some(p) => draw_workspace(ui, cx, &p),
        None => {
            cx.st.dev.sel = None;
            cx.st.dev.edit = None;
            draw_list(ui, cx);
        }
    }
    draw_dialogs(cx);
}

fn game_of<'a>(cx: &'a Cx, p: &Project) -> Option<&'a InstView> {
    cx.snap.dev.iter().find(|v| v.inst.id == p.instance_id)
}

/// A short status for a project: text and colour.
fn status_of(p: &Project, inst: Option<&InstView>, rt: &RtView) -> (String, Color32) {
    let Some(i) = inst else { return ("Choose a game version".into(), AMBER()) };
    match i.status.state.as_str() {
        "installing" => {
            let t = if i.status.phase.is_empty() { "Setting up the game…".to_string() } else { i.status.phase.clone() };
            (t, ACCENT())
        }
        "running" => {
            if rt.phase == Phase::Building {
                ("Running · building…".into(), ACCENT())
            } else if !rt.restart.is_empty() {
                ("Running · restart needed".into(), AMBER())
            } else if p.kind == Kind::Mod {
                ("Running · live updates on".into(), GREEN())
            } else {
                ("Running".into(), GREEN())
            }
        }
        _ => ("Ready".into(), MUTED()),
    }
}

/* ------------------------------------------------------------------ */
/* Project list                                                        */
/* ------------------------------------------------------------------ */

fn draw_list(ui: &mut Ui, cx: &mut Cx) {
    let mut open: Option<String> = None;
    let mut create = false;
    let projects = cx.h.app.dev.list();
    let any_live = cx.snap.dev.iter().any(|v| v.status.state != "idle");
    if any_live {
        cx.ctx.request_repaint_after(std::time::Duration::from_millis(400));
    }
    egui::ScrollArea::vertical().id_salt("dev-list").auto_shrink([false, false]).show(ui, |ui| {
        centered(ui, 1040.0, |ui, w| {
            page_header(ui, "Developer", "Build and test your own mods and packs. Run any Minecraft version with any loader, and see your changes without leaving your world.");
            if projects.is_empty() {
                welcome(ui, &mut create);
                return;
            }
            let (_, used) = grid_width(w, 320.0, 14.0);
            centered(ui, used + 2.0, |ui, _| {
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = vec2(14.0, 14.0);
                    let (rect, resp) = ui.allocate_exact_size(vec2(320.0, 112.0), Sense::click());
                    let hov = resp.hovered();
                    ui.painter().rect_filled(rect, 16.0, alpha(VIOLET(), if hov { 0.16 } else { 0.07 }));
                    ui.painter().rect_stroke(rect, 16.0, Stroke::new(1.5_f32, if hov { ACCENT() } else { DIALOG_LINE() }));
                    ui.painter().text(rect.center() - vec2(0.0, 12.0), egui::Align2::CENTER_CENTER, "+", font_bold(34.0), ACCENT());
                    ui.painter().text(rect.center() + vec2(0.0, 24.0), egui::Align2::CENTER_CENTER, "New project", font_med(14.0), TEXT());
                    if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                        create = true;
                    }
                    for p in projects.iter() {
                        let (rect, resp) = ui.allocate_exact_size(vec2(320.0, 112.0), Sense::click());
                        let hov = resp.hovered();
                        ui.painter().rect_filled(rect, 16.0, if hov { PANEL2() } else { PANEL() });
                        ui.painter().rect_stroke(rect, 16.0, Stroke::new(1.0_f32, if hov { line_hot() } else { LINE() }));
                        let inst = game_of(cx, p);
                        let rt = cx.h.app.dev.view(&p.id);
                        let (status, col) = status_of(p, inst, &rt);
                        let tw = rect.width() - 32.0;
                        let name = fit(ui, &p.name, font_bold(16.0), tw);
                        ui.painter().text(rect.min + vec2(16.0, 26.0), egui::Align2::LEFT_CENTER, name, font_bold(16.0), TEXT());
                        let meta = match inst {
                            Some(i) => format!("{}  ·  Minecraft {}  ·  {}", p.kind.label(), i.inst.mc, loader_name(&i.inst.loader)),
                            None => format!("{}  ·  no game yet", p.kind.label()),
                        };
                        let meta = fit(ui, &meta, font_med(12.0), tw);
                        ui.painter().text(rect.min + vec2(16.0, 50.0), egui::Align2::LEFT_CENTER, meta, font_med(12.0), ACCENT());
                        let st = fit(ui, &status, font_reg(12.5), tw);
                        ui.painter().text(rect.min + vec2(16.0, 74.0), egui::Align2::LEFT_CENTER, st, font_reg(12.5), col);
                        let path = fit(ui, &p.path, font_reg(11.5), tw);
                        ui.painter().text(rect.min + vec2(16.0, 94.0), egui::Align2::LEFT_CENTER, path, font_reg(11.5), MUTED());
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
        cx.st.dev.dlg = Dlg::New(NewProject { name: String::new(), path: String::new(), kind: Kind::Mod });
    }
    if let Some(id) = open {
        open_project(cx, &id);
    }
}

fn open_project(cx: &mut Cx, id: &str) {
    cx.st.dev.edit = cx.h.app.dev.get(id).map(|p| Edit::from(&p));
    cx.st.dev.sel = Some(id.to_string());
}

fn welcome(ui: &mut Ui, create: &mut bool) {
    centered(ui, 680.0, |ui, pw| {
        panel(ui, pw, false, |ui| {
            panel_title(ui, "Make your first project", false);
            ui.add_space(4.0);
            for (n, t) in [
                ("1", "Point Blitz at the folder of your mod, resource pack or data pack."),
                ("2", "Pick the Minecraft version and loader to test it in: Fabric, Quilt, Forge, NeoForge or vanilla, any version."),
                ("3", "Press Launch. Save a file and your change is built and applied to the running game; when it cannot be, one button restarts and puts you back in your world."),
            ] {
                ui.horizontal_top(|ui| {
                    ui.label(bold(n, 16.0).color(ACCENT()));
                    ui.add(egui::Label::new(reg(t, 14.0)).wrap());
                });
            }
            ui.add_space(8.0);
            if btn(ui, "New project", Kind2::Primary, true, vec2(170.0, 42.0)).clicked() {
                *create = true;
            }
        });
    });
}

// the widgets module's button kinds share a name with the project kinds
use super::widgets::Kind as Kind2;

/* ------------------------------------------------------------------ */
/* One project                                                         */
/* ------------------------------------------------------------------ */

fn draw_workspace(ui: &mut Ui, cx: &mut Cx, p: &Project) {
    let rt = cx.h.app.dev.view(&p.id);
    let inst = game_of(cx, p).cloned();
    let state = inst.as_ref().map(|i| i.status.state.clone()).unwrap_or_else(|| "idle".into());
    if state != "idle" || rt.phase != Phase::Idle {
        cx.ctx.request_repaint_after(std::time::Duration::from_millis(300));
    }
    let mut a = Acts::default();
    if cx.st.dev.edit.as_ref().map(|e| e.id != p.id).unwrap_or(true) {
        cx.st.dev.edit = Some(Edit::from(p));
    }
    let running = state == "running";
    let setting_up = state == "installing";
    let busy = rt.phase != Phase::Idle;
    let has_game = inst.is_some();

    egui::ScrollArea::vertical().id_salt("dev-ws").auto_shrink([false, false]).show(ui, |ui| {
        centered(ui, 1040.0, |ui, w| {
            top_bar(ui, p, inst.as_ref(), &rt, running, setting_up, busy, has_game, &mut a);
            ui.add_space(12.0);
            let wide = w >= 860.0;
            let gap = 14.0;
            let lw = if wide { ((w - gap) * 0.58).floor() } else { w };
            let rw = if wide { w - gap - lw } else { w };
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing = vec2(gap, gap);
                ui.allocate_ui_with_layout(vec2(lw, 0.0), egui::Layout::top_down(egui::Align::Min), |ui| {
                    ui.set_width(lw);
                    live_panel(ui, lw, p, &rt, running, &mut a);
                    ui.add_space(12.0);
                    output_panel(ui, lw, &rt);
                    if !wide {
                        ui.add_space(12.0);
                        game_panel(ui, lw, inst.as_ref(), &mut a);
                        ui.add_space(12.0);
                        settings_panel(ui, cx, lw, p, &mut a);
                    }
                });
                if wide {
                    ui.allocate_ui_with_layout(vec2(rw, 0.0), egui::Layout::top_down(egui::Align::Min), |ui| {
                        ui.set_width(rw);
                        game_panel(ui, rw, inst.as_ref(), &mut a);
                        ui.add_space(12.0);
                        settings_panel(ui, cx, rw, p, &mut a);
                    });
                }
            });
            ui.add_space(30.0);
        });
    });
    run_acts(cx, p, inst.as_ref(), a);
}

#[allow(clippy::too_many_arguments)]
fn top_bar(ui: &mut Ui, p: &Project, inst: Option<&InstView>, rt: &RtView, running: bool, setting_up: bool, busy: bool, has_game: bool, a: &mut Acts) {
    card_frame().inner_margin(Margin::symmetric(16.0, 10.0)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            if btn_small(ui, "< All projects", Kind2::Ghost, true, vec2(124.0, 36.0)).clicked() {
                a.back = true;
            }
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                let name_w = (ui.available_width() - 470.0).max(80.0);
                let title = fit(ui, &p.name, font_bold(17.0), name_w);
                ui.label(bold(title, 17.0));
                let (status, col) = status_of(p, inst, rt);
                ui.label(reg(status, 12.5).color(col));
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if running {
                    if btn(ui, "Stop", Kind2::Danger, true, vec2(80.0, 38.0)).clicked() {
                        a.stop = true;
                    }
                    let kind = if rt.restart.is_empty() { Kind2::Ghost } else { Kind2::Primary };
                    if btn(ui, "Restart & rejoin", kind, !busy, vec2(150.0, 38.0)).clicked() {
                        a.restart = true;
                    }
                } else if setting_up {
                    btn(ui, "Setting up…", Kind2::Ghost, false, vec2(130.0, 38.0));
                } else if btn(ui, "Launch", Kind2::Primary, has_game && !busy, vec2(110.0, 38.0)).clicked() {
                    a.launch = true;
                }
                if p.kind == Kind::Mod && btn(ui, "Build now", Kind2::Ghost, !busy && has_game, vec2(104.0, 38.0)).clicked() {
                    a.build = true;
                }
            });
        });
    });
}

fn live_panel(ui: &mut Ui, w: f32, p: &Project, rt: &RtView, running: bool, a: &mut Acts) {
    panel(ui, w, false, |ui| {
        panel_title(ui, "Live updates", false);
        let mut auto = p.auto;
        if ui.checkbox(&mut auto, reg("Apply changes when I save a file", 14.0)).changed() {
            a.auto = Some(auto);
        }
        hint(
            ui,
            match p.kind {
                Kind::Mod => "Saved code is built and swapped into the running game, so you stay in your world. Edits inside a method apply instantly. Anything bigger (a new method, field or class, or files inside the jar) needs a restart, and this tells you when.",
                Kind::Resources => "Saved files are copied into the game. In the game, press F3+T to reload the resources.",
                Kind::Data => "Saved files are copied into the world's datapacks folder. In the game, run /reload.",
            },
        );
        ui.add_space(6.0);
        let (txt, col) = if rt.message.is_empty() {
            (if running { "Waiting for you to save a file.".to_string() } else { "Press Launch to start the game.".to_string() }, MUTED())
        } else {
            (rt.message.clone(), if rt.ok { TEXT() } else { danger_soft() })
        };
        match rt.phase {
            Phase::Building => {
                ui.label(med("Building…", 14.0).color(ACCENT()));
            }
            Phase::Applying => {
                ui.label(med("Applying to the running game…", 14.0).color(ACCENT()));
            }
            Phase::Idle => {
                ui.add(egui::Label::new(reg(txt, 13.5).color(col)).wrap());
            }
        }
        if !rt.restart.is_empty() {
            ui.add_space(8.0);
            egui::Frame::none().fill(rgba(0xffc857, 0.06)).rounding(12.0).stroke(Stroke::new(1.0_f32, rgba(0xffc857, 0.35))).inner_margin(Margin::same(12.0)).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(bold("A restart is needed for the latest changes", 13.5).color(AMBER()));
                for r in &rt.restart {
                    ui.add(egui::Label::new(reg(format!("•  {}", r), 12.5).color(MUTED())).wrap());
                }
                ui.add_space(4.0);
                hint(ui, "Use “Restart & rejoin” above. The game closes, rebuilds, and opens straight back into the world or server you were in.");
            });
        }
        if rt.applied > 0 {
            ui.add_space(6.0);
            hint(ui, &format!("{} update{} applied this session.", rt.applied, if rt.applied == 1 { "" } else { "s" }));
        }
    });
}

fn output_panel(ui: &mut Ui, w: f32, rt: &RtView) {
    panel(ui, w, false, |ui| {
        panel_title(ui, "Build output", false);
        egui::Frame::none().fill(FIELD_BG()).rounding(10.0).stroke(Stroke::new(1.0_f32, LINE())).inner_margin(Margin::same(10.0)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            egui::ScrollArea::vertical().id_salt("dev-out").max_height(260.0).min_scrolled_height(120.0).stick_to_bottom(true).auto_shrink([false, true]).show(ui, |ui| {
                if rt.log.is_empty() {
                    ui.label(reg("Nothing yet. Build messages show here.", 12.5).color(MUTED()));
                }
                for l in &rt.log {
                    let low = l.to_lowercase();
                    let col = if l.starts_with('—') {
                        TEXT()
                    } else if low.contains("error") || low.contains("failed") {
                        danger_soft()
                    } else if low.contains("warn") {
                        AMBER()
                    } else {
                        MUTED()
                    };
                    ui.add(egui::Label::new(egui::RichText::new(l).font(egui::FontId::monospace(12.0)).color(col)).wrap());
                }
            });
        });
    });
}

fn game_panel(ui: &mut Ui, w: f32, inst: Option<&InstView>, a: &mut Acts) {
    panel(ui, w, false, |ui| {
        panel_title(ui, "Game", false);
        match inst {
            None => {
                hint(ui, "This project has no game yet. Pick any Minecraft version and a loader to test it in.");
                if btn(ui, "Choose version and loader", Kind2::Primary, true, vec2(w - 42.0, 40.0)).clicked() {
                    a.choose_game = true;
                }
            }
            Some(i) => {
                ui.label(bold(format!("Minecraft {}", i.inst.mc), 16.0));
                let lv = if i.inst.loader_version.is_empty() { String::new() } else { format!("  {}", i.inst.loader_version) };
                ui.label(reg(format!("{}{}", loader_name(&i.inst.loader), lv), 13.5).color(MUTED()));
                ui.add_space(6.0);
                let bw = ((w - 42.0 - 16.0) / 3.0).floor() - 2.0;
                ui.horizontal(|ui| {
                    if btn_small(ui, "Game log", Kind2::Ghost, true, vec2(bw, 32.0)).clicked() {
                        a.log = true;
                    }
                    if btn_small(ui, "Folder", Kind2::Ghost, true, vec2(bw, 32.0)).clicked() {
                        a.folder = true;
                    }
                    if btn_small(ui, "Change", Kind2::Ghost, i.status.state == "idle", vec2(bw, 32.0)).on_hover_text("Pick a different version or loader (this replaces the current game)").clicked() {
                        a.choose_game = true;
                    }
                });
            }
        }
    });
}

fn settings_panel(ui: &mut Ui, cx: &mut Cx, w: f32, p: &Project, a: &mut Acts) {
    let inner = w - 42.0 - 26.0; // text boxes add their own padding to the width
    let Some(e) = cx.st.dev.edit.as_mut() else { return };
    panel(ui, w, false, |ui| {
        panel_title(ui, "Project settings", false);
        label(ui, "Name");
        field(ui, &mut e.name, "My mod", inner);
        label(ui, "Folder");
        ui.horizontal(|ui| {
            field(ui, &mut e.path, "Path to the project", inner - 96.0);
            if btn_small(ui, "Browse", Kind2::Ghost, true, vec2(80.0, 32.0)).clicked() {
                a.browse = true;
            }
        });
        match p.kind {
            Kind::Mod => {
                ui.checkbox(&mut e.build, reg("Build with a command", 14.0));
                if e.build {
                    label(ui, "Build command");
                    field(ui, &mut e.cmd, crate::devtools::runner::default_build_cmd(), inner);
                    hint(ui, "Runs in the project folder. The usual Gradle build is the default.");
                }
                label(ui, "Finished jar");
                field(ui, &mut e.jar, "build/libs/*.jar", inner);
                hint(ui, "Where the built jar ends up. A * matches any text in the file name.");
            }
            Kind::Data => {
                label(ui, "World to put the pack in");
                field(ui, &mut e.world, "the world opened last", inner);
            }
            Kind::Resources => {}
        }
        label(ui, "Watch these files (optional)");
        field(ui, &mut e.watch, "src, build.gradle", inner);
        hint(ui, "Comma separated. Leave empty to watch the usual files for this kind of project.");
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            if btn(ui, "Save settings", Kind2::Primary, true, vec2((inner + 26.0 - 10.0) * 0.55, 38.0)).clicked() {
                a.save = true;
            }
            if btn(ui, "Remove", Kind2::Danger, true, vec2((inner + 26.0 - 10.0) * 0.42, 38.0)).clicked() {
                a.remove = true;
            }
        });
    });
}

fn run_acts(cx: &mut Cx, p: &Project, inst: Option<&InstView>, a: Acts) {
    let h = cx.h;
    let pid = p.id.clone();
    if a.back {
        cx.st.dev.sel = None;
        cx.st.dev.edit = None;
        return;
    }
    if a.launch {
        let id = pid.clone();
        h.act(move |app| app.dev_launch(&id));
    }
    if a.restart {
        let id = pid.clone();
        h.act(move |app| app.dev_restart(&id));
    }
    if a.build {
        let id = pid.clone();
        h.act(move |app| app.dev_build_now(&id));
    }
    if a.stop {
        if let Some(i) = inst {
            let id = i.inst.id.clone();
            h.act(move |app| {
                app.stop(&id);
                Ok(())
            });
        }
    }
    if let Some(on) = a.auto {
        let mut q = p.clone();
        q.auto = on;
        h.act(move |app| app.dev_save_project(q));
    }
    if a.choose_game {
        cx.st.create = Some(CreateState::for_project(h, cx.snap, &p.id, &p.name));
    }
    if a.log {
        if let Some(i) = inst {
            cx.st.console_id = i.inst.id.clone();
            h.set_console(&i.inst.id);
            cx.st.console_from = Some(View::Dev);
            cx.st.view = View::Console;
        }
    }
    if a.folder {
        if let Some(i) = inst {
            let id = i.inst.id.clone();
            h.act(move |app| app.open_game_folder(&id));
        }
    }
    if a.browse {
        browse(cx, PickFor::Edit);
    }
    if a.save {
        if let Some(e) = &cx.st.dev.edit {
            let q = e.apply(p);
            if q.name.is_empty() {
                h.toast("The project needs a name.", true);
            } else {
                h.act(move |app| app.dev_save_project(q));
            }
        }
    }
    if a.remove {
        cx.st.dev.dlg = Dlg::Remove { id: p.id.clone(), name: p.name.clone(), with_game: true };
    }
}

fn browse(cx: &mut Cx, target: PickFor) {
    let slot = cx.st.dev.pick.clone();
    let ctx = cx.ctx.clone();
    std::thread::spawn(move || {
        if let Some(p) = rfd::FileDialog::new().set_title("Choose the project folder").pick_folder() {
            *slot.lock().unwrap() = Some((target, p));
        }
        ctx.request_repaint();
    });
}

/* ------------------------------------------------------------------ */
/* Dialogs                                                             */
/* ------------------------------------------------------------------ */

fn draw_dialogs(cx: &mut Cx) {
    let ctx = cx.ctx.clone();
    let esc = ctx.input(|i| i.key_pressed(egui::Key::Escape));
    let mut close = esc;
    let mut browse_new = false;
    let mut create: Option<(String, Kind, String)> = None;
    let mut remove: Option<(String, bool)> = None;
    match &mut cx.st.dev.dlg {
        Dlg::None => return,
        Dlg::New(n) => {
            dialog(&ctx, "dev-new", 560.0, |ui| {
                let w = ui.available_width();
                ui.label(bold("New project", 20.0));
                label(ui, "What are you making?");
                ui.horizontal_wrapped(|ui| {
                    for k in Kind::ALL {
                        let on = n.kind == k;
                        let b = egui::Button::new(med(k.label(), 13.5).color(if on { TEXT() } else { MUTED() }))
                            .fill(if on { alpha(VIOLET(), 0.2) } else { overlay(0.04) })
                            .stroke(Stroke::new(if on { 1.5_f32 } else { 1.0_f32 }, if on { VIOLET() } else { LINE() }))
                            .rounding(18.0)
                            .min_size(vec2(0.0, 34.0));
                        if ui.add(b).clicked() {
                            n.kind = k;
                        }
                    }
                });
                hint(ui, n.kind.hint());
                label(ui, "Folder");
                ui.horizontal(|ui| {
                    field(ui, &mut n.path, "Path to your project", w - 26.0 - 96.0);
                    if btn_small(ui, "Browse", Kind2::Ghost, true, vec2(80.0, 32.0)).clicked() {
                        browse_new = true;
                    }
                });
                label(ui, "Name");
                field(ui, &mut n.name, "My mod", w - 26.0);
                clip(&mut n.name, 60);
                let can = !n.path.trim().is_empty();
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if btn(ui, "Create project", Kind2::Primary, can, vec2(150.0, 42.0)).clicked() {
                            create = Some((n.name.clone(), n.kind, n.path.clone()));
                        }
                        if btn(ui, "Cancel", Kind2::Ghost, true, vec2(110.0, 42.0)).clicked() {
                            close = true;
                        }
                    });
                });
            });
        }
        Dlg::Remove { id, name, with_game } => {
            dialog(&ctx, "dev-remove", 500.0, |ui| {
                ui.label(bold("Remove this project?", 20.0));
                ui.add(egui::Label::new(reg(format!("\u{201c}{}\u{201d} will be taken out of Blitz. Your project files are never touched.", name), 14.0).color(MUTED())).wrap());
                ui.add_space(4.0);
                ui.checkbox(with_game, reg("Also delete this project's game (any worlds in it are lost)", 14.0));
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if btn(ui, "Remove", Kind2::Danger, true, vec2(110.0, 42.0)).clicked() {
                            remove = Some((id.clone(), *with_game));
                        }
                        if btn(ui, "Cancel", Kind2::Ghost, true, vec2(110.0, 42.0)).clicked() {
                            close = true;
                        }
                    });
                });
            });
        }
    }
    if browse_new {
        browse(cx, PickFor::New);
    }
    if let Some((name, kind, path)) = create {
        let name = if name.trim().is_empty() { PathBuf::from(&path).file_name().map(|f| f.to_string_lossy().to_string()).unwrap_or_default() } else { name };
        match cx.h.app.dev_add(&name, kind, &path) {
            Ok(p) => {
                open_project(cx, &p.id);
                close = true;
            }
            Err(e) => cx.h.toast(e.to_string(), true),
        }
    }
    if let Some((id, with_game)) = remove {
        match cx.h.app.dev_remove(&id, with_game) {
            Ok(()) => {
                cx.st.dev.sel = None;
                cx.st.dev.edit = None;
                close = true;
            }
            Err(e) => cx.h.toast(e.to_string(), true),
        }
    }
    if close {
        cx.st.dev.dlg = Dlg::None;
    }
}
