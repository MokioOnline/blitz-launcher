//! Settings screen.

use eframe::egui::{self, Align, Align2, Id, Layout, Order, Painter, Pos2, Rect, Sense, Stroke, Ui};

use super::dialogs::{ConfirmAction, ConfirmDlg};
use super::theme::*;
use super::widgets::*;
use super::{Cx, View};
use crate::app::Settings;

/// The pages of the settings menu, in sidebar order.
#[derive(Clone, Copy, PartialEq)]
pub enum Section {
    Account,
    General,
    Client,
    Launcher,
    Customize,
    Developer,
    Data,
}

const SECTIONS: [Section; 7] = [
    Section::Account,
    Section::General,
    Section::Client,
    Section::Launcher,
    Section::Customize,
    Section::Developer,
    Section::Data,
];

impl Section {
    fn title(self) -> &'static str {
        match self {
            Section::Account => "Account",
            Section::General => "General",
            Section::Client => "Client",
            Section::Launcher => "Launcher",
            Section::Customize => "Customize",
            Section::Developer => "Developer",
            Section::Data => "Data & storage",
        }
    }

    fn subtitle(self) -> &'static str {
        match self {
            Section::Account => "Who you are signed in as, and removing Blitz.",
            Section::General => "Account switching.",
            Section::Client => "The in-game Blitz Client.",
            Section::Launcher => "How Blitz itself behaves.",
            Section::Customize => "Make Blitz look the way you like.",
            Section::Developer => "Tools for mod and pack projects.",
            Section::Data => "Where your game files live, updates, and removing Blitz.",
        }
    }
}

/// The three positions of the settings sidebar.
#[derive(Clone, Copy, PartialEq)]
pub enum SideMode {
    /// Icon and name.
    Full,
    /// Icons only.
    Icons,
    /// Nothing but the button that brings it back.
    Closed,
}

impl SideMode {
    fn next(self) -> SideMode {
        match self {
            SideMode::Full => SideMode::Icons,
            SideMode::Icons => SideMode::Closed,
            SideMode::Closed => SideMode::Full,
        }
    }

    fn width(self) -> f32 {
        match self {
            SideMode::Full => 208.0,
            SideMode::Icons => 66.0,
            SideMode::Closed => 40.0,
        }
    }
}

pub struct SetState {
    pub section: Section,
    /// Which page of Customize is open.
    pub custom: super::customize_view::Page,
    /// Which page of Launcher / Client settings is open.
    pub launcher_sub: super::subpages::Sub,
    pub client_sub: super::subpages::Sub,
    /// The Blitz Client's own memory and Java options being edited, and which instance they came from.
    pub cli_mem: i64,
    pub cli_jvm: String,
    pub cli_for: String,
    pub cli_w: String,
    pub cli_h: String,
    pub cli_full: bool,
    pub side: SideMode,
    pub java: String,
    pub jvm: String,
    pub w: String,
    pub h: String,
    pub confirm: String,
    pub mem: i64,
    pub full: bool,
    pub console: bool,
    /// The Blitz Client's own "open the game log" switch (never shared with `console`).
    pub client_console: bool,
    pub auto_update: bool,
    pub developer: bool,
    pub multi_account: bool,
    pub auto_play_client: bool,
}

impl SetState {
    pub fn new() -> SetState {
        SetState {
            section: Section::General,
            custom: super::customize_view::Page::Home,
            launcher_sub: super::subpages::Sub::Home,
            client_sub: super::subpages::Sub::Home,
            cli_mem: 0,
            cli_jvm: String::new(),
            cli_for: String::new(),
            cli_w: String::new(),
            cli_h: String::new(),
            cli_full: false,
            side: SideMode::Full,
            java: String::new(),
            jvm: String::new(),
            w: String::new(),
            h: String::new(),
            confirm: String::new(),
            mem: 0,
            full: false,
            console: false,
            client_console: false,
            auto_update: true,
            developer: false,
            multi_account: false,
            auto_play_client: false,
        }
    }

    pub fn fill(&mut self, st: &Settings) {
        self.java = st.java_path.clone();
        self.jvm = st.jvm_args.clone();
        self.w = if st.width > 0 { st.width.to_string() } else { String::new() };
        self.h = if st.height > 0 { st.height.to_string() } else { String::new() };
        self.mem = st.default_memory_mb;
        self.full = st.fullscreen;
        self.console = st.console_on_launch;
        self.client_console = st.client_console_on_launch;
        self.auto_update = st.auto_update;
        self.developer = st.developer;
        self.multi_account = st.multi_account;
        self.auto_play_client = st.auto_play_client;
    }
}

/* ------------------------------------------------------------------ */
/* Sidebar                                                             */
/* ------------------------------------------------------------------ */

const TOGGLE: f32 = 34.0;
const ITEM_H: f32 = 42.0;
const PAD: f32 = 10.0;

fn pt(x: f32, y: f32, k: f32, ox: f32, oy: f32) -> Pos2 {
    egui::pos2(ox + x * k, oy + y * k)
}

/// A closed-ish curve through `(cx, cy)` with radii `(rx, ry)` from angle `a0` to `a1` (radians).
fn arc(cx: f32, cy: f32, rx: f32, ry: f32, a0: f32, a1: f32) -> Vec<(f32, f32)> {
    let n = 18;
    (0..=n)
        .map(|i| {
            let a = a0 + (a1 - a0) * i as f32 / n as f32;
            (cx + rx * a.cos(), cy + ry * a.sin())
        })
        .collect()
}

fn polyline(p: &Painter, pts: &[(f32, f32)], k: f32, ox: f32, oy: f32, st: Stroke) {
    let v: Vec<Pos2> = pts.iter().map(|(x, y)| pt(*x, *y, k, ox, oy)).collect();
    p.add(egui::Shape::line(v, st));
}

/// A 20px icon with its top-left corner at `(x, y)`.
fn section_icon(p: &Painter, sec: Section, x: f32, y: f32, col: egui::Color32) {
    let k = 20.0 / 24.0;
    let st = Stroke::new(1.7_f32, col);
    let pi = std::f32::consts::PI;
    match sec {
        Section::Account => {
            // head and shoulders
            p.circle_stroke(pt(12.0, 8.0, k, x, y), 4.0 * k, st);
            polyline(p, &arc(12.0, 21.0, 8.0, 7.0, pi, 2.0 * pi), k, x, y, st);
        }
        Section::General => super::draw_icon(p, "settings", x, y, col),
        Section::Client => super::draw_icon(p, "client", x, y, col),
        Section::Launcher => {
            // a play button in a circle
            p.circle_stroke(pt(12.0, 12.0, k, x, y), 9.0 * k, st);
            polyline(p, &[(10.0, 8.0), (16.0, 12.0), (10.0, 16.0), (10.0, 8.0)], k, x, y, st);
        }
        Section::Customize => {
            // a palette: round body with paint dots
            p.circle_stroke(pt(12.0, 12.0, k, x, y), 9.0 * k, st);
            for (a, b) in [(8.0, 10.0), (12.0, 7.0), (16.0, 10.0), (8.5, 15.0)] {
                p.circle_filled(pt(a, b, k, x, y), 1.4 * k, col);
            }
        }
        Section::Developer => super::draw_icon(p, "code", x, y, col),
        Section::Data => {
            // a database cylinder
            polyline(p, &arc(12.0, 6.0, 8.0, 3.0, 0.0, 2.0 * pi), k, x, y, st);
            polyline(p, &[(4.0, 6.0), (4.0, 18.0)], k, x, y, st);
            polyline(p, &[(20.0, 6.0), (20.0, 18.0)], k, x, y, st);
            polyline(p, &arc(12.0, 18.0, 8.0, 3.0, 0.0, pi), k, x, y, st);
            polyline(p, &arc(12.0, 12.0, 8.0, 3.0, 0.0, pi), k, x, y, st);
        }
    }
}

/// The little "sidebar" glyph on the toggle button; its left pane shows the current position.
fn toggle_icon(p: &Painter, c: Pos2, mode: SideMode, col: egui::Color32) {
    let r = Rect::from_center_size(c, egui::vec2(18.0, 14.0));
    p.rect_stroke(r, 3.0, Stroke::new(1.6_f32, col));
    let pane = match mode {
        SideMode::Full => 7.0,
        SideMode::Icons => 3.5,
        SideMode::Closed => 0.0,
    };
    if pane > 0.0 {
        p.rect_filled(Rect::from_min_size(r.min + egui::vec2(1.5, 1.5), egui::vec2(pane, r.height() - 3.0)), 1.5, col);
    }
}

/// Draw the sidebar into a `w` x `h` slot and return the page that was clicked, if any.
fn draw_sidebar(ui: &mut Ui, cx: &mut Cx, w: f32, h: f32) {
    let mode = cx.st.set.side;
    let (rect, _) = ui.allocate_exact_size(egui::vec2(w, h), Sense::hover());
    // everything is clipped to the slot, so the sidebar can slide while it resizes
    let p = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));

    if mode != SideMode::Closed {
        p.rect_filled(rect, 18.0, PANEL());
        p.rect_stroke(rect, 18.0, Stroke::new(1.0_f32, LINE()));
    }

    // the button that moves the sidebar through its three positions
    let bx = match mode {
        SideMode::Full => rect.right() - PAD - TOGGLE,
        SideMode::Icons => rect.center().x - TOGGLE / 2.0,
        SideMode::Closed => rect.left(),
    };
    let by = match mode {
        SideMode::Closed => rect.top(),
        _ => rect.top() + PAD,
    };
    let brect = Rect::from_min_size(egui::pos2(bx, by), egui::vec2(TOGGLE, TOGGLE));
    let bresp = ui.interact(brect, Id::new("settings_side_toggle"), Sense::click());
    let (bfill, bstroke) = if bresp.hovered() { (overlay(0.09), line_hot()) } else { (overlay(0.05), LINE()) };
    p.rect_filled(brect, 10.0, bfill);
    p.rect_stroke(brect, 10.0, Stroke::new(1.0_f32, bstroke));
    toggle_icon(&p, brect.center(), mode, if bresp.hovered() { TEXT() } else { MUTED() });
    let tip = match mode {
        SideMode::Full => "Shrink to icons",
        SideMode::Icons => "Hide the sidebar",
        SideMode::Closed => "Show the sidebar",
    };
    if bresp.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(tip).clicked() {
        cx.st.set.side = mode.next();
    }

    if mode == SideMode::Closed {
        return;
    }
    if mode == SideMode::Full {
        p.text(
            egui::pos2(rect.left() + PAD + 8.0, rect.top() + PAD + TOGGLE / 2.0),
            Align2::LEFT_CENTER,
            "Settings",
            font_bold(16.0),
            TEXT(),
        );
    }

    let mut y = rect.top() + PAD + TOGGLE + 14.0;
    for (i, sec) in SECTIONS.iter().enumerate() {
        let r = Rect::from_min_size(egui::pos2(rect.left() + PAD, y), egui::vec2(w - PAD * 2.0, ITEM_H));
        y += ITEM_H + 4.0;
        let resp = ui.interact(r, Id::new(("settings_side_item", i)), Sense::click());
        let active = cx.st.set.section == *sec;
        if active {
            p.rect_filled(r, 12.0, alpha(VIOLET(), 0.16));
            p.rect_filled(
                Rect::from_min_size(egui::pos2(r.left(), r.top() + 9.0), egui::vec2(3.0, r.height() - 18.0)),
                1.5,
                VIOLET(),
            );
        } else if resp.hovered() {
            p.rect_filled(r, 12.0, overlay(0.05));
        }
        let col = if active || resp.hovered() { TEXT() } else { MUTED() };
        if mode == SideMode::Full {
            section_icon(&p, *sec, r.left() + 14.0, r.center().y - 10.0, col);
            p.text(egui::pos2(r.left() + 46.0, r.center().y), Align2::LEFT_CENTER, sec.title(), font_med(14.5), col);
        } else {
            section_icon(&p, *sec, r.center().x - 10.0, r.center().y - 10.0, col);
        }
        let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
        let resp = if mode == SideMode::Icons { resp.on_hover_text(sec.title()) } else { resp };
        if resp.clicked() {
            cx.st.set.section = *sec;
            match *sec {
                Section::Launcher => cx.st.set.launcher_sub = super::subpages::Sub::Home,
                Section::Client => cx.st.set.client_sub = super::subpages::Sub::Home,
                _ => {}
            }
            if *sec == Section::Customize {
                // clicking Customize always starts at its front page
                cx.st.set.custom = super::customize_view::Page::Home;
                super::appearance_view::close_editor(cx);
            }
        }
    }
}

/* ------------------------------------------------------------------ */
/* Page                                                                */
/* ------------------------------------------------------------------ */

pub fn draw_settings(ui: &mut Ui, cx: &mut Cx) {
    let total_w = ui.available_width();
    let total_h = ui.available_height();
    // glide between the three sidebar widths
    let side_w = ui.ctx().animate_value_with_time(Id::new("settings_side_w"), cx.st.set.side.width(), 0.16);
    let gap = if cx.st.set.side == SideMode::Closed { 14.0 } else { 26.0 };
    let content_w = (total_w - side_w - gap).max(200.0);

    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        ui.allocate_ui_with_layout(egui::vec2(side_w, total_h), Layout::top_down(Align::Min), |ui| {
            draw_sidebar(ui, cx, side_w, total_h);
        });
        ui.add_space(gap);
        ui.allocate_ui_with_layout(egui::vec2(content_w, total_h), Layout::top_down(Align::Min), |ui| {
            ui.spacing_mut().item_spacing.x = 10.0;
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                centered(ui, 700.0, |ui, w| draw_section(ui, cx, w));
                // room to scroll the last panel clear of the floating Save button
                ui.add_space(96.0);
            });
        });
    });
    if save_button(ui.ctx()) {
        save_settings(cx);
    }
}

/// The Save button floats in the bottom right corner of the window, whichever page is open.
fn save_button(ctx: &egui::Context) -> bool {
    let mut clicked = false;
    egui::Area::new(Id::new("settings_save"))
        .order(Order::Middle)
        .anchor(Align2::RIGHT_BOTTOM, egui::vec2(-44.0, -30.0))
        .show(ctx, |ui| {
            let size = egui::vec2(184.0, 50.0);
            let (r, _) = ui.allocate_exact_size(size, Sense::hover());
            let resp = ui.interact(r, Id::new("settings_save_btn"), Sense::click());
            let (hot, down) = (resp.hovered(), resp.is_pointer_button_down_on());
            // a soft glow under the button that grows a little when the pointer is on it
            let lift = if down { 0.0 } else if hot { 10.0 } else { 6.0 };
            let rounding = 16.0;
            let glow = egui::Shadow { offset: egui::vec2(0.0, lift), blur: 22.0, spread: 0.0, color: alpha(VIOLET(), if hot { 0.55 } else { 0.38 }) };
            let p = ui.painter();
            p.add(glow.as_shape(r, rounding));
            let body = if down { lerp(VIOLET(), egui::Color32::BLACK, 0.18) } else if hot { lerp(VIOLET(), egui::Color32::WHITE, 0.12) } else { VIOLET() };
            p.rect_filled(r, rounding, body);
            // a light sheen over the top half and a fine edge make it look raised
            let top = Rect::from_min_max(r.min, egui::pos2(r.right(), r.center().y));
            p.rect_filled(top, egui::Rounding { nw: rounding, ne: rounding, sw: 0.0, se: 0.0 }, lerp(body, egui::Color32::WHITE, 0.10));
            p.rect_stroke(r, rounding, Stroke::new(1.0_f32, primary_edge()));
            // the words sit exactly in the middle of the button
            p.text(r.center(), Align2::CENTER_CENTER, "Save settings", font_bold(15.5), ON_PRIMARY());
            clicked = resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked();
        });
    clicked
}

/// Every page edits the same draft, so one Save stores them all.
fn save_settings(cx: &mut Cx) {
    let s = &cx.st.set;
    let mut req = cx.snap.settings.clone();
    req.java_path = s.java.clone();
    req.default_memory_mb = s.mem;
    req.jvm_args = s.jvm.clone();
    req.width = s.w.parse().unwrap_or(0);
    req.height = s.h.parse().unwrap_or(0);
    req.fullscreen = s.full;
    req.console_on_launch = s.console;
    req.client_console_on_launch = s.client_console;
    req.auto_update = s.auto_update;
    req.developer = s.developer;
    req.multi_account = s.multi_account;
    req.auto_play_client = s.auto_play_client;
    cx.h.spawn(move |h| {
        h.report(h.app.update_settings(req), "Settings saved");
        h.refresh();
    });
}

/// Updating Blitz. Shown on the Account page and again on Data & storage.
fn updates_panel(ui: &mut Ui, pw: f32, s: &mut SetState) {
    panel(ui, pw, false, |ui| {
        panel_title(ui, "Updates", false);
        ui.checkbox(&mut s.auto_update, reg("Update Blitz automatically when a new version is released", 14.0));
        ui.horizontal(|ui| {
            if btn_small(ui, "Check for updates now", Kind::Ghost, true, egui::vec2(190.0, 30.0)).clicked() {
                crate::updater::request_check();
            }
            hint(ui, &crate::updater::status_line());
        });
        hint(ui, &format!("This is Blitz {}. Press Save to keep the automatic updates choice.", crate::updater::VERSION));
    });
}

/// Removing Blitz from this computer. Shown on the Account page and again on Data & storage.
fn remove_panel(ui: &mut Ui, pw: f32, s: &mut SetState, wipe: &mut Option<&'static str>) {
    panel(ui, pw, true, |ui| {
        panel_title(ui, "Remove Blitz from this computer", true);
        hint(
            ui,
            "Permanently deletes everything Blitz stored here: all instances, worlds, mods, settings, downloaded Java and game files. This cannot be undone. Back up any worlds you want to keep first (open an instance's Folder).",
        );
        ui.label(reg("Type DELETE to unlock", 14.0));
        field(ui, &mut s.confirm, "", pw - 42.0);
        let ok = s.confirm == "DELETE";
        ui.horizontal(|ui| {
            let bw = (pw - 42.0 - 10.0) / 2.0;
            if btn(ui, "Erase all data", Kind::Danger, ok, egui::vec2(bw, 42.0)).clicked() {
                *wipe = Some("data");
            }
            if btn(ui, "Uninstall Blitz completely", Kind::Danger, ok, egui::vec2(bw, 42.0)).clicked() {
                *wipe = Some("uninstall");
            }
        });
        hint(ui, "\"Erase all data\" keeps the program. \"Uninstall\" also deletes the Blitz program file itself.");
    });
}

fn draw_section(ui: &mut Ui, cx: &mut Cx, pw: f32) {
    let sec = cx.st.set.section;
    if sec == Section::Customize {
        // Customize has its own pages and headers
        super::customize_view::draw(ui, cx, pw);
        return;
    }
    if sec == Section::Launcher {
        super::subpages::draw_launcher(ui, cx, pw);
        return;
    }
    if sec == Section::Client {
        super::subpages::draw_client(ui, cx, pw);
        return;
    }
    page_header(ui, sec.title(), sec.subtitle());
    let mut wipe: Option<&'static str> = None;
    let mut open_account = false;
    {
        let s = &mut cx.st.set;
        match sec {
            Section::Account => {
                let name = cx
                    .snap
                    .profile
                    .as_ref()
                    .map(|p| p.name.clone())
                    .filter(|n| !n.is_empty())
                    .unwrap_or_else(|| if cx.snap.auth.name.is_empty() { "Signed in".into() } else { cx.snap.auth.name.clone() });
                panel(ui, pw, false, |ui| {
                    panel_title(ui, "Signed in as", false);
                    ui.label(bold(name, 22.0).color(ACCENT()));
                    hint(ui, "Your skin, cape and sign-in live on the Account page.");
                    ui.add_space(4.0);
                    if btn(ui, "Open account and skin", Kind::Primary, true, egui::vec2(220.0, 42.0)).clicked() {
                        open_account = true;
                    }
                });
                ui.add_space(8.0);
                // updates, then removing Blitz: always the last two things on this page
                updates_panel(ui, pw, s);
                ui.add_space(8.0);
                remove_panel(ui, pw, s, &mut wipe);
            }
            Section::General => {
                panel(ui, pw, false, |ui| {
                    panel_title(ui, "Easy account switching", false);
                    let label = if s.multi_account { "On" } else { "Off" };
                    if switch(ui, &mut s.multi_account, label) {
                        // applies at once, no need to press Save
                        let mut req = cx.snap.settings.clone();
                        req.multi_account = s.multi_account;
                        cx.h.spawn(move |h| {
                            h.report(h.app.update_settings(req), "Saved");
                            h.refresh();
                        });
                    }
                    hint(
                        ui,
                        "Adds an account menu to the top right of the launcher and the client. It lists every account you have added, and one click switches to it. Press + Add account there to add another. Accounts you already added never have to sign in again.",
                    );
                });
                ui.add_space(8.0);
                panel(ui, pw, false, |ui| {
                    panel_title(ui, "Start with this device", false);
                    if switch(ui, &mut s.auto_play_client, "Start the Blitz Client when this device turns on") {
                        // applies at once, no need to press Save
                        let mut req = cx.snap.settings.clone();
                        req.auto_play_client = s.auto_play_client;
                        cx.h.spawn(move |h| {
                            h.report(h.app.update_settings(req), "Saved");
                            h.refresh();
                        });
                    }
                    hint(
                        ui,
                        "When you log in to this computer, Blitz starts by itself, uses your saved sign-in and starts the Blitz Client. The files it needs are downloaded the first time. You only sign in with Microsoft once.",
                    );
                });
            }
            Section::Client | Section::Launcher => {}
            Section::Customize => {}
            Section::Developer => {
                panel(ui, pw, false, |ui| {
                    panel_title(ui, "Developer", false);
                    ui.checkbox(&mut s.developer, reg("Turn on the Developer menu", 14.0));
                    hint(
                        ui,
                        "Adds a Developer button to the sidebar: run Minecraft in any version with Fabric, Quilt, Forge or NeoForge from your own mod and pack projects. Saved code changes are built and applied to the running game, and one button restarts it and drops you back in your world.",
                    );
                });
            }
            Section::Data => {
                panel(ui, pw, false, |ui| {
                    panel_title(ui, "Storage", false);
                    if cx.snap.data_dir.is_empty() {
                        hint(ui, "Blitz has not stored any game data yet.");
                    } else {
                        hint(ui, &format!("Game data is stored in {}", cx.snap.data_dir));
                    }
                });
                ui.add_space(8.0);
                updates_panel(ui, pw, s);
                ui.add_space(8.0);
                remove_panel(ui, pw, s, &mut wipe);
            }
        }
    }
    if open_account {
        cx.st.view = View::Account;
        cx.st.console_id.clear();
        cx.h.set_console("");
        cx.h.load_profile();
    }
    if let Some(mode) = wipe {
        let (msg, ok) = if mode == "uninstall" {
            ("Uninstall Blitz and delete ALL its data, including every world? This cannot be undone.", "Uninstall")
        } else {
            ("Erase ALL Blitz data, including every world? This cannot be undone.", "Erase all data")
        };
        cx.st.confirm = Some(ConfirmDlg {
            title: "Are you sure?".into(),
            msg: msg.into(),
            ok: ok.into(),
            danger: true,
            action: ConfirmAction::Wipe(mode.to_string()),
        });
    }
}
