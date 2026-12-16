//! The Blitz window: sign-in gate, sidebar, screens, dialogs and toasts.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use eframe::egui::{self, Align, Align2, Layout, Margin, Order, Sense, Stroke, TextureHandle};

pub mod account;
pub mod account_menu;
pub mod client_view;
pub mod customize_view;
pub mod fonts;
pub mod dev_view;
pub mod dialogs;
pub mod images;
pub mod library;
pub mod mods_view;
pub mod packs_view;
pub mod settings_view;
pub mod skin3d;
pub mod state;
pub mod theme;
pub mod widgets;

use crate::app::App;
use crate::util;
use dialogs::{ConfirmDlg, CreateState, EditState};
use images::{color_image, decode_image, ImageCache};
use state::{Handle, Snap};
use theme::*;
use widgets::*;

#[derive(Clone, Copy, PartialEq)]
pub enum View {
    Library,
    Console,
    Mods,
    Packs,
    Account,
    Settings,
    /// The Blitz Client pages (only reachable in client mode).
    Client,
    /// The Developer menu (only when it is switched on in Settings).
    Dev,
}

/// Whether Blitz shows the launcher or the in-game client.
#[derive(Clone, Copy, PartialEq)]
pub enum Mode {
    Launcher,
    Client,
}

/// Everything the screens may touch in one frame.
pub struct Cx<'a> {
    pub h: &'a Handle,
    pub snap: &'a Snap,
    pub st: &'a mut UiState,
    pub img: &'a ImageCache,
    pub ctx: &'a egui::Context,
}

pub struct UiState {
    pub view: View,
    pub mode: Mode,
    /// Launcher page to return to when leaving client mode.
    pub last_view: View,
    pub client: client_view::ClientState,
    pub dev: dev_view::DevState,
    /// Where Back goes from the game log, when it was not opened from the Library.
    pub console_from: Option<View>,
    pub create: Option<CreateState>,
    pub edit: Option<EditState>,
    pub confirm: Option<ConfirmDlg>,
    pub mods: mods_view::ModsState,
    pub acct: account::AcctState,
    pub packs: packs_view::PacksState,
    pub set: settings_view::SetState,
    pub menu: account_menu::MenuState,
    pub gate_busy: Arc<AtomicBool>,
    pub console_id: String,
    pub logo: TextureHandle,
    pub head: Option<(String, TextureHandle)>,
    pub acct_pick: Option<Arc<std::sync::Mutex<Option<PathBuf>>>>,
}

pub struct BlitzApp {
    h: Handle,
    st: UiState,
    img: ImageCache,
    icons: ImageCache,
    /// Started with `--play-client`: go to client mode and press Play once signed in.
    auto_play: bool,
}

impl BlitzApp {
    pub fn new(cc: &eframe::CreationContext<'_>, app: Arc<App>) -> BlitzApp {
        let look = crate::appearance::Appearance::load(&app.root);
        theme::apply_theme(&cc.egui_ctx, &look.active());
        theme::apply_font(&cc.egui_ctx, &look.font);
        let h = Handle::new(app.clone(), cc.egui_ctx.clone());
        h.start_background();
        crate::updater::start(app.clone(), cc.egui_ctx.clone());
        let logo_img = decode_image(include_bytes!("../../assets/logo.png"), 0).expect("embedded logo");
        let logo = cc.egui_ctx.load_texture("logo", color_image(&logo_img), egui::TextureOptions::LINEAR);
        let st = UiState {
            view: View::Library,
            mode: Mode::Launcher,
            last_view: View::Library,
            client: client_view::ClientState::new(),
            dev: dev_view::DevState::new(),
            console_from: None,
            create: None,
            edit: None,
            confirm: None,
            mods: mods_view::ModsState::new(),
            acct: account::AcctState::new(),
            packs: packs_view::PacksState::new(),
            set: settings_view::SetState::new(),
            menu: account_menu::MenuState::new(),
            gate_busy: Arc::new(AtomicBool::new(false)),
            console_id: String::new(),
            logo,
            head: None,
            acct_pick: None,
        };
        let auto_play = crate::blitzclient::wants_auto_play(std::env::args()) || app.settings().auto_play_client;
        let mut st = st;
        if auto_play {
            st.mode = Mode::Client;
            st.view = View::Client;
        }
        BlitzApp {
            h,
            st,
            img: ImageCache::new(app.clone(), cc.egui_ctx.clone(), 0),
            icons: ImageCache::new(app, cc.egui_ctx.clone(), 96),
            auto_play,
        }
    }
}

impl eframe::App for BlitzApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        let snap = self.h.snapshot();
        let dropped: Vec<PathBuf> =
            ctx.input(|i| i.raw.dropped_files.iter().filter_map(|f| f.path.clone()).collect());
        if !dropped.is_empty() && self.st.view == View::Mods && snap.auth.signed_in {
            mods_view::add_jars(&self.h, &self.st.mods.target, dropped);
        }
        {
            let mut cx = Cx { h: &self.h, snap: &snap, st: &mut self.st, img: &self.img, ctx };
            if let Some(msg) = &snap.gone {
                draw_gone(&mut cx, msg);
            } else if !snap.auth.signed_in {
                draw_gate(&mut cx);
            } else {
                draw_update_banner(&mut cx);
                draw_shell(&mut cx, &self.icons);
                dialogs::draw_create(&mut cx);
                dialogs::draw_edit(&mut cx);
                dialogs::draw_confirm(&mut cx);
                account_menu::draw_add_dialog(&mut cx);
            }
        }
        // `--play-client`: once signed in, start the game exactly as if Play had been pressed
        if self.auto_play && snap.auth.signed_in && snap.gone.is_none() {
            self.auto_play = false;
            self.h.toast("Starting Blitz Client…", false);
            self.h.act(|app| app.launch_client());
        }
        // leaving the mod browser frees its results and icons (coming back searches afresh)
        if self.st.view != View::Mods && self.st.mods.unload() {
            self.icons.clear();
        }
        draw_toasts(ctx, &self.h);
    }
}

/// A bar along the top when a newer version has been downloaded and only needs a restart.
fn draw_update_banner(cx: &mut Cx) {
    let Some(v) = crate::updater::ready_version() else { return };
    let busy = cx.h.app.game_active();
    let mut go = false;
    egui::TopBottomPanel::top("update-banner")
        .frame(
            egui::Frame::none()
                .fill(lerp(PANEL2(), VIOLET(), 0.12))
                .stroke(Stroke::new(1.0_f32, LINE()))
                .inner_margin(Margin::symmetric(16.0, 8.0)),
        )
        .show(cx.ctx, |ui| {
            ui.horizontal(|ui| {
                ui.label(med(&format!("Blitz {} is ready.", v), 14.0).color(ACCENT()));
                ui.label(reg(if busy { "Restart once the game is closed." } else { "Restart to start using it." }, 13.5).color(MUTED()));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if btn_small(ui, "Restart now", Kind::Primary, !busy, egui::vec2(130.0, 30.0)).clicked() {
                        go = true;
                    }
                });
            });
        });
    if go {
        if let Some(e) = crate::updater::restart(&cx.h.app.root) {
            cx.h.toast(format!("Could not restart: {}", e), true);
        }
    }
}

/* ------------------------------------------------------------------ */
/* Goodbye screen                                                      */
/* ------------------------------------------------------------------ */

fn draw_gone(cx: &mut Cx, msg: &str) {
    egui::CentralPanel::default().show(cx.ctx, |ui| {
        ui.vertical_centered(|ui| {
            ui.add_space(ui.available_height() / 2.0 - 40.0);
            ui.label(bold(msg, 24.0));
            ui.label(reg("Everything was removed from this computer. You can close this window.", 14.0).color(MUTED()));
        });
    });
}

/* ------------------------------------------------------------------ */
/* Sign-in gate                                                        */
/* ------------------------------------------------------------------ */

fn draw_gate(cx: &mut Cx) {
    let (h, snap, ctx) = (cx.h, cx.snap, cx.ctx);
    let st = &snap.auth;
    let mut title = "Sign in to play".to_string();
    let mut body = "Sign in with your Minecraft account so the game opens with your name, skin and account. You have to sign in before anything in the launcher works. Minecraft logins go through Microsoft's page, so use the same email and password you use for Minecraft.".to_string();
    let mut err_msg = String::new();
    let mut hint_text = String::new();
    let mut code = String::new();
    let mut link = String::new();
    let mut btn_label = "Sign in with Minecraft".to_string();
    let mut link_btn = String::new();
    let mut waiting = false;
    match &st.flow {
        _ if st.verifying => {
            title = "Checking your sign-in…".into();
            body = format!(
                "Confirming {} with Microsoft. Blitz only opens once your Minecraft account has been verified.",
                if st.name.is_empty() { "your account" } else { &st.name }
            );
            if !st.verify_error.is_empty() {
                err_msg = format!("{} Trying again automatically.", st.verify_error);
            }
            btn_label.clear();
            link_btn = "Sign in with a different account".into();
        }
        Some(f) if f.state == "pending" => {
            title = "Sign in to your Minecraft account".into();
            body = "A sign-in page should have opened (Minecraft accounts sign in through Microsoft's page). Enter this code there and log in with the same email and password you use for Minecraft.".into();
            code = f.user_code.clone();
            link = f.verify_url.clone();
            waiting = true;
            btn_label.clear();
            link_btn = "Cancel".into();
        }
        Some(f) if f.state == "finishing" => {
            title = "Almost there…".into();
            body = "Linking your Minecraft account…".into();
            btn_label.clear();
        }
        other => {
            hint_text = "This launcher only signs in through its own registered Minecraft login. It cannot be pointed anywhere else.".into();
            if let Some(f) = other {
                if f.state == "error" {
                    err_msg = f.err.clone();
                    btn_label = "Try again".into();
                }
            }
        }
    }
    ctx.request_repaint_after(Duration::from_millis(500));
    egui::CentralPanel::default().show(ctx, |ui| {
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            let bw = 480.0f32.min(ui.available_width() - 48.0);
            ui.add_space(((ui.available_height() - 560.0) / 2.0).max(24.0));
            ui.vertical_centered(|ui| {
                egui::Frame::none()
                    .fill(rgba(0x121127, 0.92))
                    .rounding(26.0)
                    .stroke(Stroke::new(1.0_f32, DIALOG_LINE()))
                    .inner_margin(Margin::same(32.0))
                    .show(ui, |ui| {
                        ui.set_width(bw - 64.0);
                        ui.vertical_centered(|ui| {
                            ui.add(egui::Image::new((cx.st.logo.id(), egui::vec2(112.0, 112.0))).rounding(56.0));
                            ui.label(bold("Blitz", 38.0).color(ACCENT()));
                            ui.label(bold(title.clone(), 21.0));
                            ui.label(reg(body.clone(), 14.0).color(MUTED()));
                            if !code.is_empty() {
                                let spaced: String = code.chars().map(|c| c.to_string()).collect::<Vec<_>>().join(" ");
                                let r = egui::Frame::none()
                                    .fill(alpha(FIELD_BG(), 0.8))
                                    .rounding(16.0)
                                    .stroke(Stroke::new(1.0_f32, DIALOG_LINE()))
                                    .inner_margin(Margin::symmetric(10.0, 14.0))
                                    .show(ui, |ui| {
                                        ui.set_width(bw - 64.0 - 20.0);
                                        ui.vertical_centered(|ui| ui.label(mono(spaced, 30.0).color(ACCENT())));
                                    })
                                    .response
                                    .interact(Sense::click())
                                    .on_hover_cursor(egui::CursorIcon::PointingHand);
                                if r.clicked() {
                                    ctx.copy_text(code.clone());
                                    h.toast("Code copied", false);
                                }
                                let lr = ui.add(egui::Label::new(reg(format!("Page: {}", link), 13.0).color(ACCENT())).sense(Sense::click()));
                                if lr.clicked() {
                                    util::open_verify_url(&link);
                                }
                            }
                            if waiting {
                                ui.label(reg("Waiting for you to finish…", 14.0).color(MUTED()));
                            }
                            if !err_msg.is_empty() {
                                ui.label(reg(err_msg.clone(), 13.0).color(DANGER()));
                            }
                            if !btn_label.is_empty() {
                                let busy = cx.st.gate_busy.load(Ordering::SeqCst);
                                if btn(ui, &btn_label, Kind::Primary, !busy, egui::vec2(bw - 64.0, 48.0)).clicked() {
                                    cx.st.gate_busy.store(true, Ordering::SeqCst);
                                    let flag = cx.st.gate_busy.clone();
                                    h.spawn(move |h| {
                                        h.app.cancel_login();
                                        if let Err(e) = h.app.start_login() {
                                            h.toast(e.to_string(), true);
                                        }
                                        flag.store(false, Ordering::SeqCst);
                                        h.repaint();
                                    });
                                }
                            }
                            if !link_btn.is_empty() {
                                let r = ui.add(egui::Label::new(reg(link_btn.clone(), 13.5).color(MUTED()).underline()).sense(Sense::click()));
                                if r.clicked() {
                                    if st.verifying {
                                        h.app.set_account(None);
                                    } else {
                                        h.app.cancel_login();
                                    }
                                    h.repaint();
                                }
                            }
                            if !hint_text.is_empty() {
                                ui.label(reg(hint_text.clone(), 12.5).color(MUTED()));
                            }
                        });
                    });
            });
        });
    });
}

/* ------------------------------------------------------------------ */
/* Shell: sidebar + current view                                       */
/* ------------------------------------------------------------------ */

fn draw_icon(p: &egui::Painter, kind: &str, x: f32, y: f32, col: egui::Color32) {
    let k = 20.0 / 24.0;
    let pt = |a: f32, b: f32| egui::pos2(x + a * k, y + b * k);
    let st = Stroke::new(1.7_f32, col);
    match kind {
        "library" => {
            for (a, b) in [(3.0, 3.0), (14.0, 3.0), (3.0, 14.0), (14.0, 14.0)] {
                p.rect_stroke(egui::Rect::from_min_size(pt(a, b), egui::vec2(7.0 * k, 7.0 * k)), 2.0, st);
            }
        }
        "mods" => {
            let pts = [(12., 3.), (20., 7.5), (20., 16.5), (12., 21.), (4., 16.5), (4., 7.5), (12., 3.)];
            for i in 0..6 {
                p.line_segment([pt(pts[i].0, pts[i].1), pt(pts[i + 1].0, pts[i + 1].1)], st);
            }
            p.line_segment([pt(12., 12.), pt(20., 7.5)], st);
            p.line_segment([pt(12., 12.), pt(12., 21.)], st);
            p.line_segment([pt(12., 12.), pt(4., 7.5)], st);
        }
        "packs" => {
            // a little pixel canvas with a few painted squares
            p.rect_stroke(egui::Rect::from_min_size(pt(3.0, 3.0), egui::vec2(18.0 * k, 18.0 * k)), 3.0, st);
            for (a, b) in [(7.0, 7.0), (13.0, 7.0), (10.0, 13.0), (16.0, 13.0)] {
                p.rect_filled(egui::Rect::from_min_size(pt(a, b), egui::vec2(4.0 * k, 4.0 * k)), 1.0, col);
            }
        }
        "code" => {
            // angle brackets and a slash: </>
            p.line_segment([pt(8., 6.), pt(2., 12.)], st);
            p.line_segment([pt(2., 12.), pt(8., 18.)], st);
            p.line_segment([pt(16., 6.), pt(22., 12.)], st);
            p.line_segment([pt(22., 12.), pt(16., 18.)], st);
            p.line_segment([pt(14., 4.), pt(10., 20.)], st);
        }
        "client" => {
            // a lightning bolt, for Blitz
            let pts = [(13., 2.), (5., 13.), (11., 13.), (10., 22.), (19., 10.), (13., 10.), (13., 2.)];
            for i in 0..6 {
                p.line_segment([pt(pts[i].0, pts[i].1), pt(pts[i + 1].0, pts[i + 1].1)], st);
            }
        }
        _ => {
            p.line_segment([pt(4., 7.), pt(14., 7.)], st);
            p.line_segment([pt(18., 7.), pt(20., 7.)], st);
            p.line_segment([pt(4., 17.), pt(6., 17.)], st);
            p.line_segment([pt(10., 17.), pt(20., 17.)], st);
            p.circle_stroke(pt(16., 7.), 2.4, st);
            p.circle_stroke(pt(8., 17.), 2.4, st);
        }
    }
}

fn nav_item(ui: &mut egui::Ui, icon: &str, label: &str, active: bool) -> bool {
    nav_item_tex(ui, icon, label, active, None)
}

fn nav_item_tex(ui: &mut egui::Ui, icon: &str, label: &str, active: bool, tex: Option<&TextureHandle>) -> bool {
    let w = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(w, 44.0), Sense::click());
    let p = ui.painter();
    if active {
        p.rect_filled(rect, 12.0, alpha(VIOLET(), 0.16));
        p.rect_filled(
            egui::Rect::from_min_size(egui::pos2(rect.left() - 14.0, rect.top() + 9.0), egui::vec2(4.0, rect.height() - 18.0)),
            2.0,
            VIOLET(),
        );
    } else if resp.hovered() {
        p.rect_filled(rect, 12.0, overlay(0.05));
    }
    let col = if active || resp.hovered() { TEXT() } else { MUTED() };
    if let Some(t) = tex {
        let r = egui::Rect::from_min_size(egui::pos2(rect.left() + 12.0, rect.top() + 10.0), egui::vec2(24.0, 24.0));
        p.image(t.id(), r, uv_full(), egui::Color32::WHITE);
    } else {
        draw_icon(p, icon, rect.left() + 14.0, rect.top() + 12.0, col);
    }
    p.text(egui::pos2(rect.left() + 46.0, rect.center().y), Align2::LEFT_CENTER, label, font_med(14.5), col);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}

fn head_texture(cx: &mut Cx) -> Option<TextureHandle> {
    let url = cx.snap.profile.as_ref()?.skin.as_ref()?.url.clone();
    if let Some((u, t)) = &cx.st.head {
        if *u == url {
            return Some(t.clone());
        }
    }
    let sk = cx.img.get_img(&format!("tex:{}", url))?;
    let mut pix = vec![0u8; 8 * 8 * 4];
    for y in 0..8usize {
        for x in 0..8usize {
            let o = (y * 8 + x) * 4;
            let s = ((8 + y) * sk.w + 8 + x) * 4;
            pix[o..o + 4].copy_from_slice(&sk.pix[s..s + 4]);
            if sk.h >= 32 {
                let s2 = ((8 + y) * sk.w + 40 + x) * 4;
                if sk.pix[s2 + 3] > 128 {
                    pix[o..o + 4].copy_from_slice(&sk.pix[s2..s2 + 4]);
                }
            }
        }
    }
    let ci = egui::ColorImage::from_rgba_unmultiplied([8, 8], &pix);
    let tex = cx.ctx.load_texture("head", ci, egui::TextureOptions::NEAREST);
    cx.st.head = Some((url, tex.clone()));
    Some(tex)
}

fn draw_shell(cx: &mut Cx, icons: &ImageCache) {
    let ctx = cx.ctx;
    client_view::handle_shortcut(cx);
    let head = head_texture(cx);
    egui::SidePanel::left("side")
        .exact_width(232.0)
        .resizable(false)
        .frame(
            egui::Frame::none()
                .fill(SIDEBAR())
                .stroke(Stroke::new(1.0_f32, LINE()))
                .inner_margin(Margin::symmetric(14.0, 18.0)),
        )
        .show(ctx, |ui| {
            client_view::draw_brand(ui, cx);
            ui.add_space(14.0);
            // client mode has no menu: just its one page
            if cx.st.mode == Mode::Launcher {
                if nav_item(ui, "library", "Library", matches!(cx.st.view, View::Library | View::Console)) {
                    cx.st.view = View::Library;
                    cx.st.console_id.clear();
                    cx.h.set_console("");
                }
                if nav_item(ui, "mods", "Browse mods", cx.st.view == View::Mods) {
                    mods_view::open_mods(cx, None);
                }
                if nav_item(ui, "packs", "Texture Packs", cx.st.view == View::Packs) {
                    let again = cx.st.view == View::Packs;
                    cx.st.view = View::Packs;
                    cx.st.console_id.clear();
                    cx.h.set_console("");
                    cx.st.packs.reset_view(again);
                }
            } else if nav_item(ui, "client", "Play", matches!(cx.st.view, View::Client | View::Console)) {
                cx.st.view = View::Client;
                cx.st.console_id.clear();
                cx.h.set_console("");
            }
            ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
                // account card
                let w = ui.available_width();
                let (rect, resp) = ui.allocate_exact_size(egui::vec2(w, 60.0), Sense::click());
                let on = cx.st.view == View::Account;
                ui.painter().rect_filled(rect, 14.0, PANEL2());
                let bc = if resp.hovered() || on { line_hot() } else { LINE() };
                ui.painter().rect_stroke(rect, 14.0, Stroke::new(1.0_f32, bc));
                let av = egui::Rect::from_min_size(rect.min + egui::vec2(10.0, 11.0), egui::vec2(38.0, 38.0));
                ui.painter().rect_filled(av, 9.0, FIELD_BG());
                if let Some(t) = &head {
                    ui.painter().image(
                        t.id(),
                        av.shrink(1.0),
                        uv_full(),
                        egui::Color32::WHITE,
                    );
                }
                let name = cx
                    .snap
                    .profile
                    .as_ref()
                    .map(|p| p.name.clone())
                    .filter(|n| !n.is_empty())
                    .unwrap_or_else(|| if cx.snap.auth.name.is_empty() { "Signed in".into() } else { cx.snap.auth.name.clone() });
                let name = fit(ui, &name, font_bold(14.0), w - 70.0);
                ui.painter().text(rect.min + egui::vec2(59.0, 23.0), Align2::LEFT_CENTER, name, font_bold(14.0), TEXT());
                ui.painter().text(
                    rect.min + egui::vec2(59.0, 41.0),
                    Align2::LEFT_CENTER,
                    "Account and skin",
                    font_reg(12.0),
                    MUTED(),
                );
                if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                    cx.st.view = View::Account;
                    cx.st.console_id.clear();
                    cx.h.set_console("");
                    cx.h.load_profile();
                }
                ui.add_space(4.0);
                if nav_item(ui, "settings", "Settings", cx.st.view == View::Settings) {
                    cx.st.view = View::Settings;
                    cx.st.console_id.clear();
                    cx.h.set_console("");
                    cx.st.set.fill(&cx.snap.settings);
                }
                if cx.snap.settings.developer {
                    if nav_item(ui, "code", "Developer", cx.st.view == View::Dev) {
                        cx.st.view = View::Dev;
                        cx.st.console_id.clear();
                        cx.h.set_console("");
                    }
                } else if cx.st.view == View::Dev {
                    // the menu was switched off while open
                    cx.st.view = View::Library;
                }
                ui.separator();
            });
        });

    // the account menu (only when several accounts are switched on)
    account_menu::draw_topbar(cx);

    egui::CentralPanel::default()
        .frame(egui::Frame::none().fill(BG()).inner_margin(if cx.st.view == View::Packs {
            // the texture workspace wants room
            Margin { left: 24.0, right: 24.0, top: 20.0, bottom: 16.0 }
        } else {
            Margin { left: 40.0, right: 40.0, top: 30.0, bottom: 20.0 }
        }))
        .show(ctx, |ui| match cx.st.view {
            View::Console => library::draw_console(ui, cx),
            // the packs page manages its own scrolling and panels
            View::Packs => packs_view::draw_packs(ui, cx),
            // so does the developer page (it has a project list and a workspace)
            View::Dev => dev_view::draw_dev(ui, cx),
            // the settings page has its own sidebar and scrolls its content itself
            View::Settings => settings_view::draw_settings(ui, cx),
            view => {
                egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                    // every page is a centred column; each view only says how wide it likes to be
                    centered(ui, page_width(view), |ui, _| match view {
                        View::Mods => mods_view::draw_mods(ui, cx, icons),
                        View::Account => account::draw_account(ui, cx),
                        View::Client => client_view::draw_client(ui, cx),
                        _ => library::draw_library(ui, cx),
                    });
                    ui.add_space(40.0);
                });
            }
        });
}

/// How wide each page's centred column may grow.
fn page_width(view: View) -> f32 {
    match view {
        View::Library | View::Console => 1280.0,
        View::Mods | View::Packs => 1040.0,
        View::Account => 900.0,
        View::Settings => 700.0,
        View::Client => 760.0,
        View::Dev => 1120.0,
    }
}

/* ------------------------------------------------------------------ */
/* Toasts                                                              */
/* ------------------------------------------------------------------ */

fn draw_toasts(ctx: &egui::Context, h: &Handle) {
    let list: Vec<(String, bool)> = {
        let mut s = h.sh.lock().unwrap();
        let now = std::time::Instant::now();
        s.toasts.retain(|t| t.until > now);
        s.toasts.iter().map(|t| (t.msg.clone(), t.err)).collect()
    };
    if list.is_empty() {
        return;
    }
    ctx.request_repaint_after(Duration::from_millis(500));
    egui::Area::new(egui::Id::new("toasts"))
        .order(Order::Tooltip)
        .anchor(Align2::RIGHT_BOTTOM, egui::vec2(-18.0, -18.0))
        .show(ctx, |ui| {
            for (msg, err) in list.iter() {
                egui::Frame::none()
                    .fill(PANEL2())
                    .rounding(12.0)
                    .stroke(Stroke::new(1.0_f32, if *err { DANGER() } else { LINE() }))
                    .inner_margin(Margin::symmetric(16.0, 12.0))
                    .show(ui, |ui| {
                        ui.set_max_width(340.0);
                        ui.label(reg(msg.clone(), 13.5));
                    });
            }
        });
}
