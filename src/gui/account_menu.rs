//! The account menu in the top right corner: the player's head and name, and a drop-down to
//! switch between Minecraft accounts or add one. Only shown when "Use more than one Minecraft
//! account" is on in Settings.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use eframe::egui::{self, Align, Align2, Color32, Id, Layout, Margin, Order, Rect, Sense, Stroke, TextureHandle, Ui};

use super::theme::*;
use super::widgets::*;
use super::Cx;

pub struct MenuState {
    open: bool,
    /// Where the button was drawn this frame; the menu hangs below it.
    chip: Rect,
    /// The "Add account" sign-in window is open.
    adding: bool,
    saw_flow: bool,
    /// Accounts that were already added when "Add account" was pressed.
    known: Vec<String>,
    busy: Arc<AtomicBool>,
    heads: HashMap<String, TextureHandle>,
}

impl MenuState {
    pub fn new() -> MenuState {
        MenuState {
            open: false,
            chip: Rect::NOTHING,
            adding: false,
            saw_flow: false,
            known: Vec::new(),
            busy: Arc::new(AtomicBool::new(false)),
            heads: HashMap::new(),
        }
    }
}

struct Entry {
    name: String,
    uuid: String,
    skin: String,
    active: bool,
}

enum Act {
    Switch(String),
    Remove(String, String),
    Add,
}

/// The 8x8 face (with its hat layer) cut out of a skin, as a texture.
fn head_tex(cx: &mut Cx, url: &str) -> Option<TextureHandle> {
    if url.is_empty() {
        return None;
    }
    if let Some(t) = cx.st.menu.heads.get(url) {
        return Some(t.clone());
    }
    let sk = cx.img.get_img(&format!("tex:{}", url))?;
    if sk.w < 48 || sk.h < 16 || sk.pix.len() < sk.w * sk.h * 4 {
        return None;
    }
    let mut pix = vec![0u8; 8 * 8 * 4];
    for y in 0..8usize {
        for x in 0..8usize {
            let o = (y * 8 + x) * 4;
            let s = ((8 + y) * sk.w + 8 + x) * 4;
            pix[o..o + 4].copy_from_slice(&sk.pix[s..s + 4]);
            if sk.h >= 32 && sk.w >= 48 {
                let s2 = ((8 + y) * sk.w + 40 + x) * 4;
                if sk.pix[s2 + 3] > 128 {
                    pix[o..o + 4].copy_from_slice(&sk.pix[s2..s2 + 4]);
                }
            }
        }
    }
    let ci = egui::ColorImage::from_rgba_unmultiplied([8, 8], &pix);
    let tex = cx.ctx.load_texture(format!("acct-head-{}", url), ci, egui::TextureOptions::NEAREST);
    if cx.st.menu.heads.len() > 40 {
        cx.st.menu.heads.clear();
    }
    cx.st.menu.heads.insert(url.to_string(), tex.clone());
    Some(tex)
}

/// A player head, or the first letter of the name while the skin is still loading.
fn avatar(p: &egui::Painter, rect: Rect, tex: Option<&TextureHandle>, name: &str) {
    p.rect_filled(rect, 7.0, FIELD_BG());
    match tex {
        Some(t) => {
            p.image(t.id(), rect.shrink(1.0), uv_full(), Color32::WHITE);
        }
        None => {
            let c = name.chars().next().map(|c| c.to_uppercase().to_string()).unwrap_or_else(|| "?".into());
            p.text(rect.center(), Align2::CENTER_CENTER, c, font_bold(rect.height() * 0.5), ACCENT());
        }
    }
}

/// The bar along the top of the page with the account button at its right end.
pub fn draw_topbar(cx: &mut Cx) {
    if !cx.snap.settings.multi_account {
        cx.st.menu.open = false;
        cx.st.menu.chip = Rect::NOTHING;
        return;
    }
    egui::TopBottomPanel::top("account-bar")
        .exact_height(44.0)
        .resizable(false)
        .frame(egui::Frame::none().fill(page_fill()).inner_margin(Margin { left: 24.0, right: 28.0, top: 14.0, bottom: 0.0 }))
        .show(cx.ctx, |ui| {
            ui.with_layout(Layout::right_to_left(Align::Min), |ui| chip(ui, cx));
        });
    dropdown(cx);
}

fn chip(ui: &mut Ui, cx: &mut Cx) {
    let a = &cx.snap.auth;
    let name = cx
        .snap
        .profile
        .as_ref()
        .map(|p| p.name.clone())
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| if a.name.is_empty() { "Signed in".into() } else { a.name.clone() });
    let url = if !a.skin_url.is_empty() {
        a.skin_url.clone()
    } else {
        cx.snap.profile.as_ref().and_then(|p| p.skin.as_ref()).map(|s| s.url.clone()).unwrap_or_default()
    };
    let tex = head_tex(cx, &url);
    let shown = fit(ui, &name, font_med(14.0), 160.0);
    let tw = text_width(ui, &shown, font_med(14.0));
    let w = 8.0 + 28.0 + 10.0 + tw + 12.0 + 12.0 + 12.0;
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(w, 40.0), Sense::click());
    cx.st.menu.chip = rect;
    let open = cx.st.menu.open;
    let hot = resp.hovered() || open;
    let p = ui.painter();
    p.rect_filled(rect, 12.0, if hot { PANEL2() } else { PANEL() });
    p.rect_stroke(rect, 12.0, Stroke::new(1.0_f32, if hot { line_hot() } else { LINE() }));
    let av = Rect::from_min_size(rect.min + egui::vec2(8.0, 6.0), egui::vec2(28.0, 28.0));
    avatar(p, av, tex.as_ref(), &name);
    p.text(egui::pos2(av.right() + 10.0, rect.center().y), Align2::LEFT_CENTER, shown, font_med(14.0), TEXT());
    // a small chevron that flips while the menu is open
    let c = egui::pos2(rect.right() - 16.0, rect.center().y);
    let d = if open { -1.0 } else { 1.0 };
    let st = Stroke::new(1.6_f32, if hot { TEXT() } else { MUTED() });
    p.line_segment([c + egui::vec2(-4.5, -2.0 * d), c + egui::vec2(0.0, 2.5 * d)], st);
    p.line_segment([c + egui::vec2(0.0, 2.5 * d), c + egui::vec2(4.5, -2.0 * d)], st);
    if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
        cx.st.menu.open = !open;
    }
}

fn dropdown(cx: &mut Cx) {
    if !cx.st.menu.open {
        return;
    }
    let ctx = cx.ctx;
    if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
        cx.st.menu.open = false;
        return;
    }
    let a = &cx.snap.auth;
    let mut entries = vec![Entry { name: a.name.clone(), uuid: a.uuid.clone(), skin: a.skin_url.clone(), active: true }];
    for s in &a.saved {
        entries.push(Entry { name: s.name.clone(), uuid: s.uuid.clone(), skin: s.skin_url.clone(), active: false });
    }
    let texs: Vec<Option<TextureHandle>> = entries.iter().map(|e| head_tex(cx, &e.skin)).collect();

    let width = 276.0;
    let chip = cx.st.menu.chip;
    let pos = egui::pos2((chip.right() - width).max(8.0), chip.bottom() + 6.0);
    let mut act: Option<Act> = None;
    let area = egui::Area::new(Id::new("account_menu_area")).order(Order::Foreground).fixed_pos(pos).show(ctx, |ui| {
        egui::Frame::none()
            .fill(PANEL())
            .rounding(16.0)
            .stroke(Stroke::new(1.0_f32, DIALOG_LINE()))
            .shadow(egui::Shadow {
                offset: egui::vec2(0.0, 10.0),
                blur: 28.0,
                spread: 0.0,
                color: Color32::from_black_alpha(150),
            })
            .inner_margin(Margin::same(8.0))
            .show(ui, |ui| {
                ui.set_width(width - 18.0);
                ui.spacing_mut().item_spacing.y = 2.0;
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.add_space(6.0);
                    ui.label(med("ACCOUNTS", 11.0).color(MUTED()));
                });
                ui.add_space(4.0);
                for (i, e) in entries.iter().enumerate() {
                    let (r, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 46.0), Sense::hover());
                    let row = ui.interact(r, Id::new(("acct_row", i)), Sense::click());
                    let x_rect = Rect::from_center_size(egui::pos2(r.right() - 22.0, r.center().y), egui::vec2(26.0, 26.0));
                    let x_resp = if e.active { None } else { Some(ui.interact(x_rect, Id::new(("acct_rm", i)), Sense::click())) };
                    let over = ui.rect_contains_pointer(r);
                    let p = ui.painter();
                    if e.active {
                        p.rect_filled(r, 12.0, alpha(VIOLET(), 0.16));
                    } else if over {
                        p.rect_filled(r, 12.0, overlay(0.06));
                    }
                    let av = Rect::from_min_size(egui::pos2(r.left() + 8.0, r.center().y - 15.0), egui::vec2(30.0, 30.0));
                    avatar(p, av, texs[i].as_ref(), &e.name);
                    let shown = fit(ui, &e.name, font_med(14.5), width - 18.0 - 8.0 - 30.0 - 12.0 - 44.0);
                    let col = if e.active || over { TEXT() } else { soft_text() };
                    p.text(egui::pos2(av.right() + 12.0, r.center().y), Align2::LEFT_CENTER, shown, font_med(14.5), col);
                    if e.active {
                        // a tick for the account in use
                        let c = egui::pos2(r.right() - 22.0, r.center().y);
                        let st = Stroke::new(2.0_f32, ACCENT());
                        p.line_segment([c + egui::vec2(-5.0, 0.5), c + egui::vec2(-1.5, 4.0)], st);
                        p.line_segment([c + egui::vec2(-1.5, 4.0), c + egui::vec2(5.5, -4.0)], st);
                    } else if let Some(x) = &x_resp {
                        if over {
                            let hot = x.hovered();
                            if hot {
                                p.rect_filled(x_rect, 8.0, alpha(DANGER(), 0.16));
                            }
                            let st = Stroke::new(1.6_f32, if hot { DANGER() } else { MUTED() });
                            let c = x_rect.center();
                            p.line_segment([c + egui::vec2(-4.0, -4.0), c + egui::vec2(4.0, 4.0)], st);
                            p.line_segment([c + egui::vec2(-4.0, 4.0), c + egui::vec2(4.0, -4.0)], st);
                        }
                    }
                    if let Some(x) = x_resp {
                        if x.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text("Remove this account from Blitz").clicked() {
                            act = Some(Act::Remove(e.uuid.clone(), e.name.clone()));
                        }
                    }
                    if !e.active && row.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() && act.is_none() {
                        act = Some(Act::Switch(e.uuid.clone()));
                    }
                }
                ui.add_space(4.0);
                let (sep, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 1.0), Sense::hover());
                ui.painter().rect_filled(sep, 0.0, LINE());
                ui.add_space(4.0);
                // add another account
                let (r, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 42.0), Sense::hover());
                let row = ui.interact(r, Id::new("acct_add"), Sense::click());
                let hot = row.hovered();
                let p = ui.painter();
                p.rect_filled(r, 12.0, alpha(VIOLET(), if hot { 0.30 } else { 0.18 }));
                p.rect_stroke(r, 12.0, Stroke::new(1.0_f32, if hot { primary_edge() } else { line_hot() }));
                p.text(r.center(), Align2::CENTER_CENTER, "+ Add account", font_bold(14.5), ACCENT());
                if row.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                    act = Some(Act::Add);
                }
            });
    });

    // a click anywhere else closes the menu (the button itself toggles it)
    let on_chip = ctx.input(|i| i.pointer.interact_pos()).map_or(false, |p| chip.contains(p));
    if area.response.clicked_elsewhere() && !on_chip {
        cx.st.menu.open = false;
    }

    let h = cx.h;
    match act {
        Some(Act::Switch(uuid)) => {
            cx.st.menu.open = false;
            h.spawn(move |h| {
                match h.app.switch_account(&uuid) {
                    Ok(name) => {
                        {
                            let mut s = h.sh.lock().unwrap();
                            s.profile = None;
                            s.auth = h.app.auth_state();
                        }
                        h.load_profile();
                        h.toast(format!("Switched to {}", name), false);
                    }
                    Err(e) => {
                        h.sh.lock().unwrap().auth = h.app.auth_state();
                        h.toast(e.to_string(), true);
                    }
                }
                h.refresh();
            });
        }
        Some(Act::Remove(uuid, name)) => {
            h.app.remove_saved(&uuid);
            h.sh.lock().unwrap().auth = h.app.auth_state();
            h.toast(format!("Removed {}", name), false);
        }
        Some(Act::Add) => {
            cx.st.menu.open = false;
            cx.st.menu.adding = true;
            cx.st.menu.saw_flow = false;
            cx.st.menu.known = std::iter::once(cx.snap.auth.uuid.clone()).chain(cx.snap.auth.saved.iter().map(|s| s.uuid.clone())).collect();
            if !cx.st.menu.busy.swap(true, Ordering::SeqCst) {
                let flag = cx.st.menu.busy.clone();
                h.spawn(move |h| {
                    h.app.cancel_login();
                    if let Err(e) = h.app.start_login() {
                        h.toast(e.to_string(), true);
                    }
                    h.sh.lock().unwrap().auth = h.app.auth_state();
                    flag.store(false, Ordering::SeqCst);
                    h.repaint();
                });
            }
        }
        None => {}
    }
}

/// The window that walks through adding an account: Microsoft's code, then waiting for it.
pub fn draw_add_dialog(cx: &mut Cx) {
    if !cx.st.menu.adding {
        return;
    }
    let ctx = cx.ctx;
    // read the sign-in straight from the engine so this window never lags behind it
    let st = cx.h.app.auth_state();
    cx.h.sh.lock().unwrap().auth = st.clone();
    ctx.request_repaint_after(Duration::from_millis(400));

    if st.flow.is_some() {
        cx.st.menu.saw_flow = true;
    }
    let starting = cx.st.menu.busy.load(Ordering::SeqCst);
    if st.flow.is_none() {
        if cx.st.menu.saw_flow {
            // the sign-in finished: the new account is already the active one
            cx.st.menu.adding = false;
            {
                let mut s = cx.h.sh.lock().unwrap();
                s.profile = None;
            }
            cx.h.load_profile();
            if cx.st.menu.known.contains(&st.uuid) {
                cx.h.toast(format!("{} was already added. Switched to it.", st.name), false);
            } else {
                cx.h.toast(format!("Added {}", st.name), false);
            }
            return;
        }
        if !starting {
            // Microsoft could not be reached; the error is already on screen as a toast
            cx.st.menu.adding = false;
            return;
        }
    }

    let mut close = ctx.input(|i| i.key_pressed(egui::Key::Escape));
    let mut retry = false;
    let mut copy: Option<String> = None;
    let mut open_page: Option<String> = None;
    super::dialogs::dialog(ctx, "add-account-dialog", 440.0, |ui| {
        ui.label(bold("Add a Minecraft account", 19.0));
        match &st.flow {
            Some(f) if f.state == "pending" => {
                ui.label(
                    reg(
                        "A sign-in page should have opened. Enter this code there and log in with the account you want to add.",
                        14.0,
                    )
                    .color(MUTED()),
                );
                let spaced: String = f.user_code.chars().map(|c| c.to_string()).collect::<Vec<_>>().join(" ");
                let r = egui::Frame::none()
                    .fill(alpha(FIELD_BG(), 0.8))
                    .rounding(16.0)
                    .stroke(Stroke::new(1.0_f32, DIALOG_LINE()))
                    .inner_margin(Margin::symmetric(10.0, 14.0))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.vertical_centered(|ui| ui.label(mono(spaced, 28.0).color(ACCENT())));
                    })
                    .response
                    .interact(Sense::click())
                    .on_hover_cursor(egui::CursorIcon::PointingHand);
                if r.clicked() {
                    copy = Some(f.user_code.clone());
                }
                let lr = ui.add(egui::Label::new(reg(format!("Page: {}", f.verify_url), 13.0).color(ACCENT())).sense(Sense::click()));
                if lr.clicked() {
                    open_page = Some(f.verify_url.clone());
                }
                ui.label(reg("Waiting for you to finish…", 14.0).color(MUTED()));
            }
            Some(f) if f.state == "finishing" => {
                ui.label(reg("Linking your Minecraft account…", 14.0).color(MUTED()));
            }
            Some(f) => {
                ui.label(reg(f.err.clone(), 13.5).color(DANGER()));
            }
            None => {
                ui.label(reg("Contacting Microsoft…", 14.0).color(MUTED()));
            }
        }
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if matches!(&st.flow, Some(f) if f.state == "error") && btn(ui, "Try again", Kind::Primary, true, egui::vec2(130.0, 42.0)).clicked() {
                    retry = true;
                }
                if btn(ui, "Cancel", Kind::Ghost, true, egui::vec2(110.0, 42.0)).clicked() {
                    close = true;
                }
            });
        });
    });

    if let Some(c) = copy {
        ctx.copy_text(c);
        cx.h.toast("Code copied", false);
    }
    if let Some(u) = open_page {
        crate::util::open_verify_url(&u);
    }
    if retry && !cx.st.menu.busy.swap(true, Ordering::SeqCst) {
        cx.st.menu.saw_flow = false;
        let flag = cx.st.menu.busy.clone();
        cx.h.spawn(move |h| {
            h.app.cancel_login();
            if let Err(e) = h.app.start_login() {
                h.toast(e.to_string(), true);
            }
            h.sh.lock().unwrap().auth = h.app.auth_state();
            flag.store(false, Ordering::SeqCst);
            h.repaint();
        });
    }
    if close {
        cx.h.app.cancel_login();
        cx.st.menu.adding = false;
    }
}
