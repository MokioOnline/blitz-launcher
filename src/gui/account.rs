//! Account screen: 3D skin preview, skin upload, cape and player name.

use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver, Sender};

use eframe::egui::{self, Sense, Ui};

use super::dialogs::{ConfirmAction, ConfirmDlg};
use super::images::Rgba;
use super::skin3d::{build_skin, SkinModel, SkinView};
use super::theme::*;
use super::widgets::*;
use super::Cx;
use crate::util::Result;

enum Msg {
    NameCheck(Result<(bool, String)>, String),
}

pub struct AcctState {
    view: SkinView,
    model: Option<SkinModel>,
    sig: String,
    slim: bool,
    file: Option<PathBuf>,
    pub name: String,
    pub name_info: String,
    stage: Option<egui::TextureHandle>,
    cape_tex: std::collections::HashMap<String, egui::TextureHandle>,
    start: std::time::Instant,
    tx: Sender<Msg>,
    rx: Receiver<Msg>,
}

impl AcctState {
    pub fn new() -> AcctState {
        let (tx, rx) = channel();
        AcctState {
            view: SkinView::new(),
            model: None,
            sig: String::new(),
            slim: false,
            file: None,
            name: String::new(),
            name_info: String::new(),
            stage: None,
            cape_tex: std::collections::HashMap::new(),
            start: std::time::Instant::now(),
            tx,
            rx,
        }
    }
}

/// (Re)build the 3D model when the skin, arm style or cape changes.
fn sync_skin(cx: &mut Cx) {
    let Some(p) = cx.snap.profile.as_ref() else { return };
    let Some(skin) = p.skin.as_ref() else { return };
    let cape_url = p.capes.iter().find(|c| c.active).map(|c| c.url.clone());
    let slim = skin.variant == "slim";
    let sk_key = format!("tex:{}", skin.url);
    let cape_img = match &cape_url {
        Some(u) => {
            let key = format!("tex:{}", u);
            let img = cx.img.get_img(&key);
            if img.is_none() && !cx.img.failed(&key) {
                return;
            }
            img
        }
        None => None,
    };
    let Some(sk) = cx.img.get_img(&sk_key) else { return };
    let sig = format!("{}|{}|{}", skin.url, slim, cape_url.clone().unwrap_or_default());
    if sig != cx.st.acct.sig || cx.st.acct.model.is_none() {
        cx.st.acct.sig = sig;
        cx.st.acct.model = Some(build_skin(&sk, slim, cape_img.as_ref()));
    }
}

pub fn draw_account(ui: &mut Ui, cx: &mut Cx) {
    let h = cx.h;
    {
        // name availability answers
        let a = &mut cx.st.acct;
        while let Ok(Msg::NameCheck(res, nm)) = a.rx.try_recv() {
            match res {
                Ok((true, _)) => a.name_info = format!("\"{}\" is available.", nm),
                Ok((false, why)) => a.name_info = why,
                Err(e) => h.toast(e.to_string(), true),
            }
        }
    }
    sync_skin(cx);
    let w = ui.available_width();
    page_header(ui, "Account", "Your skin, cape and player name.");
    if button_row(ui, 40.0, &[("Sign out", Kind::Ghost, true, 110.0)]).is_some() {
        h.app.set_account(None);
        h.repaint();
    }
    ui.add_space(6.0);
    let profile = cx.snap.profile.clone();
    let mut reset_skin = false;
    let mut upload = false;
    let mut pick = false;
    let mut wear: Option<String> = None;
    let mut hide_cape = false;
    let mut check_name = false;
    let mut change_name = false;

    ui.horizontal_top(|ui| {
        // left column: stage
        ui.vertical(|ui| {
            ui.set_width(240.0);
            let (rect, resp) = ui.allocate_exact_size(egui::vec2(240.0, 340.0), Sense::click_and_drag());
            ui.painter().rect_filled(rect, 20.0, PANEL());
            ui.painter().rect_stroke(rect, 20.0, egui::Stroke::new(1.0_f32, LINE()));
            if resp.hovered() {
                let dy = cx.ctx.input(|i| i.raw_scroll_delta.y + i.smooth_scroll_delta.y);
                if dy != 0.0 {
                    let z = cx.st.acct.view.zoom * if dy > 0.0 { 1.08 } else { 0.92 };
                    cx.st.acct.view.zoom = z.clamp(0.6, 2.2);
                    cx.ctx.input_mut(|i| {
                        i.raw_scroll_delta = egui::Vec2::ZERO;
                        i.smooth_scroll_delta = egui::Vec2::ZERO;
                    });
                }
            }
            let now = cx.st.acct.start.elapsed().as_secs_f64();
            if resp.dragged() {
                let d = resp.drag_delta();
                let v = &mut cx.st.acct.view;
                v.yaw += d.x * 0.012;
                v.pitch = (v.pitch + d.y * 0.008).clamp(-0.7, 0.7);
                v.idle_at = now + 2.5;
            }
            {
                let v = &mut cx.st.acct.view;
                if v.spin && !resp.dragged() && now > v.idle_at {
                    v.yaw += 0.012;
                }
            }
            if let Some(model) = &cx.st.acct.model {
                let pix = model.render(240, 340, &cx.st.acct.view, now as f32);
                let ci = egui::ColorImage::from_rgba_unmultiplied([240, 340], &pix);
                if let Some(t) = cx.st.acct.stage.as_mut() {
                    t.set(ci, egui::TextureOptions::LINEAR);
                } else {
                    let t = cx.ctx.load_texture("skin-stage", ci, egui::TextureOptions::LINEAR);
                    cx.st.acct.stage = Some(t);
                }
                if let Some(t) = &cx.st.acct.stage {
                    ui.painter().image(
                        t.id(),
                        rect,
                        uv_full(),
                        egui::Color32::WHITE,
                    );
                }
                cx.ctx.request_repaint_after(std::time::Duration::from_millis(33));
            } else {
                ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, "Loading…", font_reg(13.0), MUTED());
            }
            ui.horizontal(|ui| {
                let walk = cx.st.acct.view.walk;
                let spin = cx.st.acct.view.spin;
                if btn(ui, if walk { "Stand" } else { "Walk" }, Kind::Ghost, true, egui::vec2(62.0, 30.0)).clicked() {
                    cx.st.acct.view.walk = !walk;
                }
                if btn(ui, if spin { "Pause spin" } else { "Spin" }, Kind::Ghost, true, egui::vec2(92.0, 30.0)).clicked() {
                    cx.st.acct.view.spin = !spin;
                }
                if btn(ui, "Reset view", Kind::Ghost, true, egui::vec2(90.0, 30.0)).clicked() {
                    cx.st.acct.view.reset();
                }
            });
            if let Some(p) = &profile {
                ui.vertical_centered(|ui| {
                    ui.label(bold(p.name.clone(), 18.0));
                    ui.label(reg(p.id.clone(), 11.5).color(MUTED()));
                });
            }
        });

        // right column
        let pw = (w - 250.0).clamp(300.0, 660.0);
        ui.vertical(|ui| {
            panel(ui, pw, false, |ui| {
                panel_title(ui, "Skin", false);
                hint(ui, "Upload a 64×64 PNG skin (under 24 KB). It changes everywhere you play Minecraft with this account.");
                ui.horizontal(|ui| {
                    if btn(ui, "Choose file…", Kind::Ghost, true, egui::vec2(120.0, 30.0)).clicked() {
                        pick = true;
                    }
                    let fname = cx
                        .st
                        .acct
                        .file
                        .as_ref()
                        .and_then(|p| p.file_name())
                        .map(|s| s.to_string_lossy().to_string())
                        .unwrap_or_else(|| "No file chosen".to_string());
                    ui.label(reg(fname, 13.0).color(MUTED()));
                });
                ui.horizontal(|ui| {
                    ui.radio_value(&mut cx.st.acct.slim, false, reg("Classic (4px arms)", 13.5));
                    ui.radio_value(&mut cx.st.acct.slim, true, reg("Slim (3px arms)", 13.5));
                });
                ui.horizontal(|ui| {
                    if btn(ui, "Upload skin", Kind::Primary, true, egui::vec2(150.0, 42.0)).clicked() {
                        upload = true;
                    }
                    if btn(ui, "Reset to default", Kind::Ghost, true, egui::vec2(170.0, 42.0)).clicked() {
                        reset_skin = true;
                    }
                });
            });
            ui.add_space(8.0);
            let capes = profile.as_ref().map(|p| p.capes.clone()).unwrap_or_default();
            panel(ui, pw, false, |ui| {
                panel_title(ui, "Cape", false);
                hint(ui, if capes.is_empty() { "This account doesn't own any capes." } else { "Pick which cape you wear." });
                ui.horizontal_wrapped(|ui| {
                    for c in capes.iter() {
                        ui.vertical(|ui| {
                            ui.set_width(84.0);
                            let (r, _) = ui.allocate_exact_size(egui::vec2(60.0, 96.0), Sense::hover());
                            ui.painter().rect_filled(r, 8.0, rgba(0x060510, 0.7));
                            if let Some(img) = cx.img.get_img(&format!("tex:{}", c.url)) {
                                if img.w >= 11 {
                                    if let Some(t) = cape_front(cx, &c.url, &img) {
                                        ui.painter().image(
                                            t.id(),
                                            r.shrink(1.0),
                                            uv_full(),
                                            egui::Color32::WHITE,
                                        );
                                    }
                                }
                            }
                            ui.label(reg(if c.alias.is_empty() { "Cape".to_string() } else { c.alias.clone() }, 12.0));
                            if c.active {
                                ui.label(bold("Wearing", 12.0));
                            } else if btn(ui, "Wear", Kind::Ghost, true, egui::vec2(60.0, 28.0)).clicked() {
                                wear = Some(c.id.clone());
                            }
                        });
                    }
                });
                if capes.iter().any(|c| c.active) && btn(ui, "Hide cape", Kind::Ghost, true, egui::vec2(130.0, 42.0)).clicked() {
                    hide_cape = true;
                }
            });
            ui.add_space(8.0);
            let can = profile.as_ref().map(|p| p.can_change_name).unwrap_or(true);
            panel(ui, pw, false, |ui| {
                panel_title(ui, "Player name", false);
                hint(ui, "Minecraft lets you change your name once every 30 days. Servers and friends will see the new name.");
                field(ui, &mut cx.st.acct.name, "New name (3–16 letters, numbers, _)", pw - 42.0);
                clip(&mut cx.st.acct.name, 16);
                let info = if !can {
                    "You changed your name recently. You can change it again later.".to_string()
                } else {
                    cx.st.acct.name_info.clone()
                };
                ui.label(reg(info, 12.5).color(MUTED()));
                let nm = cx.st.acct.name.trim().to_string();
                ui.horizontal(|ui| {
                    if btn(ui, "Check availability", Kind::Ghost, !nm.is_empty(), egui::vec2(190.0, 42.0)).clicked() {
                        check_name = true;
                    }
                    if btn(ui, "Change name", Kind::Primary, can && !nm.is_empty(), egui::vec2(170.0, 42.0)).clicked() {
                        change_name = true;
                    }
                });
            });
        });
    });

    let nm = cx.st.acct.name.trim().to_string();
    if pick {
        let tx_path: std::sync::Arc<std::sync::Mutex<Option<PathBuf>>> = Default::default();
        let slot = tx_path.clone();
        h.spawn(move |h| {
            if let Some(p) = rfd::FileDialog::new().set_title("Choose a skin").add_filter("PNG image", &["png"]).pick_file() {
                *slot.lock().unwrap() = Some(p);
            }
            h.repaint();
        });
        cx.st.acct_pick = Some(tx_path);
    }
    if upload {
        match cx.st.acct.file.clone() {
            None => h.toast("Choose a skin .png first.", true),
            Some(path) => {
                let slim = cx.st.acct.slim;
                h.profile_job("Skin updated", move |app| app.upload_skin(&path, slim));
                cx.st.acct.file = None;
            }
        }
    }
    if reset_skin {
        cx.st.confirm = Some(ConfirmDlg {
            title: "Reset skin".into(),
            msg: "Reset your skin to the default?".into(),
            ok: "Reset".into(),
            danger: false,
            action: ConfirmAction::ResetSkin,
        });
    }
    if let Some(id) = wear {
        h.profile_job("Cape changed", move |app| app.set_cape(&id));
    }
    if hide_cape {
        h.profile_job("Cape hidden", |app| app.hide_cape());
    }
    if check_name {
        let tx = cx.st.acct.tx.clone();
        let n2 = nm.clone();
        h.spawn(move |h| {
            let res = h.app.name_available(&n2);
            let _ = tx.send(Msg::NameCheck(res, n2));
            h.repaint();
        });
    }
    if change_name {
        cx.st.confirm = Some(ConfirmDlg {
            title: "Change name".into(),
            msg: format!("Change your Minecraft name to \"{}\"? You can't change it again for 30 days.", nm),
            ok: "Change name".into(),
            danger: false,
            action: ConfirmAction::ChangeName(nm),
        });
    }
    // a file picked in the background shows up here
    if let Some(slot) = &cx.st.acct_pick {
        let got = slot.lock().unwrap().take();
        if let Some(p) = got {
            cx.st.acct.file = Some(p);
            cx.st.acct_pick = None;
        }
    }
}

/// The front of a cape (10x16 pixels starting at 1,1) as a texture.
fn cape_front(cx: &mut Cx, url: &str, img: &Rgba) -> Option<egui::TextureHandle> {
    if let Some(t) = cx.st.acct.cape_tex.get(url) {
        return Some(t.clone());
    }
    let mut pix = vec![0u8; 10 * 16 * 4];
    for y in 0..16usize {
        for x in 0..10usize {
            let (sx, sy) = (1 + x, 1 + y);
            if sx < img.w && sy < img.h {
                let s = (sy * img.w + sx) * 4;
                let o = (y * 10 + x) * 4;
                pix[o..o + 4].copy_from_slice(&img.pix[s..s + 4]);
            }
        }
    }
    let ci = egui::ColorImage::from_rgba_unmultiplied([10, 16], &pix);
    let t = cx.ctx.load_texture(format!("cape:{}", url), ci, egui::TextureOptions::NEAREST);
    cx.st.acct.cape_tex.insert(url.to_string(), t.clone());
    Some(t)
}
