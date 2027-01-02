//! Library (instance cards) and the game console.

use eframe::egui::{self, Margin, Sense, Stroke, Ui};

use super::dialogs::{loader_name, ConfirmAction, ConfirmDlg, CreateState, EditState};
use super::theme::*;
use super::widgets::*;
use super::{mods_view, Cx, View};
use crate::app::InstView;

fn loader_colors(loader: &str) -> (egui::Color32, egui::Color32) {
    let (a, b) = match loader {
        "fabric" => (0x8b5cf6, 0x3b1d86),
        "quilt" => (0xa76bff, 0x32207a),
        "forge" => (0xff3b5c, 0x6b1530),
        "neoforge" => (0xff7a3b, 0x6b2a15),
        "stevenarella" => (0xdea584, 0x5a3a24),
        "bedrock" => (0x52a535, 0x1f4a17),
        _ => (0x4f7cff, 0x1d2a6e),
    };
    (rgb(a), rgb(b))
}

fn prog_text(i: &InstView) -> String {
    let s = &i.status;
    if s.total > 0 {
        format!("{} ({}/{})", s.phase, s.done, s.total)
    } else {
        format!("{}…", s.phase)
    }
}

const CARD_W: f32 = 300.0;

enum CardAction {
    Play(String),
    Install(String),
    Stop(String),
    Console(String),
    Mods(String),
    Folder(String),
    Options(InstView),
    Duplicate(String),
    Delete(String, String),
}

pub fn draw_library(ui: &mut Ui, cx: &mut Cx) {
    let w = ui.available_width();
    page_header(ui, "Library", "Every instance is its own copy of Minecraft, with its own version, mods and worlds.");
    match button_row(ui, 44.0, &[("+ Create instance", Kind::Primary, true, 190.0), ("Import instance", Kind::Ghost, true, 170.0)]) {
        Some(0) => cx.st.create = Some(CreateState::new(cx.h, cx.snap)),
        Some(_) => {
            cx.st.confirm = Some(ConfirmDlg {
                title: "Import an instance?".into(),
                msg: "Mods inside an instance can run programs on your computer. Only import files from people you trust.".into(),
                ok: "Choose a file".into(),
                danger: false,
                action: ConfirmAction::ImportInstance,
            });
        }
        None => {}
    }
    ui.add_space(14.0);
    let snap = cx.snap;
    let list = &snap.instances;
    if list.is_empty() {
        ui.vertical_centered(|ui| {
            ui.add_space(60.0);
            ui.add(egui::Image::new((cx.st.logo.id(), egui::vec2(120.0, 120.0))).rounding(60.0));
            ui.label(bold("No instances yet", 24.0));
            ui.label(reg("Create one to pick a Minecraft version and a mod loader, then press Play.", 14.0).color(MUTED()));
            if btn(ui, "Create your first instance", Kind::Primary, true, egui::vec2(260.0, 46.0)).clicked() {
                cx.st.create = Some(CreateState::new(cx.h, cx.snap));
            }
        });
        return;
    }
    let gap = 20.0;
    let cw = CARD_W;
    let (cols, used) = grid_width(w, cw, gap);
    let mut action: Option<CardAction> = None;
    centered(ui, used + 2.0, |ui, _| {
        for chunk in list.chunks(cols) {
            cards_row(ui, cx, chunk, cw, gap, &mut action);
            ui.add_space(gap - 10.0);
        }
    });
    if let Some(a) = action {
        apply(cx, a);
    }
}

/// One row of instance cards.
fn cards_row(ui: &mut Ui, cx: &Cx, chunk: &[InstView], cw: f32, gap: f32, action: &mut Option<CardAction>) {
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = gap;
        for i in chunk {
            ui.allocate_ui_with_layout(egui::vec2(cw, 0.0), egui::Layout::top_down(egui::Align::Min), |ui| {
                ui.set_min_width(cw);
                ui.set_max_width(cw);
                if let Some(a) = draw_card(ui, cx, i, cw) {
                    *action = Some(a);
                }
            });
        }
    });
}

fn draw_card(ui: &mut Ui, cx: &Cx, i: &InstView, w: f32) -> Option<CardAction> {
    let mut out: Option<CardAction> = None;
    let st = &i.status;
    let (accent, _) = loader_colors(&i.inst.loader);
    let id = i.inst.id.clone();
    let pad = 16.0;
    let inner = (w - 2.0 - pad * 2.0).max(120.0);
    egui::Frame::none()
        .fill(PANEL())
        .rounding(14.0)
        .stroke(Stroke::new(1.0_f32, LINE()))
        .inner_margin(Margin::same(pad))
        .show(ui, |ui| {
            ui.set_width(inner);
            ui.spacing_mut().item_spacing = egui::vec2(8.0, 10.0);
            ui.spacing_mut().button_padding = egui::vec2(4.0, 6.0);

            // accent line + name + status
            let (bar, _) = ui.allocate_exact_size(egui::vec2(inner, 3.0), Sense::hover());
            ui.painter().rect_filled(bar, 2.0, accent);

            let (dot_col, state_txt) = match st.state.as_str() {
                "running" => (GREEN(), "Running"),
                "installing" => (AMBER(), "Installing"),
                _ => (MUTED(), "Ready"),
            };
            let tex = cx.st.icons.for_instance(cx.ctx, &cx.h.app.inst_dir(&i.inst.id), &i.inst);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 12.0;
                let (ir, _) = ui.allocate_exact_size(egui::vec2(48.0, 48.0), Sense::hover());
                ui.painter().rect_filled(ir, 12.0, FIELD_BG());
                ui.painter().image(tex.id(), ir.shrink(4.0), uv_full(), egui::Color32::WHITE);
                ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 4.0;
            let name = fit(ui, &i.inst.name, font_bold(18.0), inner - 60.0);
            ui.label(bold(name, 18.0));
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                let (r, _) = ui.allocate_exact_size(egui::vec2(8.0, 8.0), Sense::hover());
                ui.painter().circle_filled(r.center(), 4.0, dot_col);
                ui.label(med(state_txt, 12.0).color(dot_col));
                ui.add_space(6.0);
                tag(ui, &loader_name(&i.inst.loader), overlay(0.07), TEXT());
                tag(ui, &i.inst.mc, overlay(0.07), MUTED());
            });
                });
            });

            if st.state == "installing" {
                progress(ui, st.done, st.total);
                ui.label(reg(fit(ui, &prog_text(i), font_reg(12.0), inner), 12.0).color(MUTED()));
            }
            if !st.err.is_empty() {
                ui.label(reg(st.err.clone(), 12.0).color(DANGER()));
            }

            // primary action
            if st.state == "running" {
                if btn(ui, "Stop", Kind::Stop, true, egui::vec2(inner, 42.0)).clicked() {
                    out = Some(CardAction::Stop(id.clone()));
                }
            } else {
                if !i.installed {
                    // the game has to be installed for this computer's system before it can be played
                    let label = if st.state == "installing" { "Installing…" } else { "Install" };
                    if btn(ui, label, Kind::Primary, st.state != "installing", egui::vec2(inner, 42.0)).clicked() {
                        out = Some(CardAction::Install(id.clone()));
                    }
                    ui.label(reg(format!("Install the game for {} to unlock Play.", os_label()), 12.0).color(MUTED()));
                } else {
                    let label = if st.state == "installing" { "Installing…" } else { "Play" };
                    if btn(ui, label, Kind::Primary, st.state != "installing", egui::vec2(inner, 42.0)).clicked() {
                        out = Some(CardAction::Play(id.clone()));
                    }
                }
            }

            // secondary actions: two even rows of three
            let gap = 8.0;
            let bwid = ((inner - gap * 2.0) / 3.0).floor() - 1.0;
            let idle = st.state == "idle";
            let modable = crate::mods::is_modded(&i.inst.loader);
            let bedrock = crate::bedrock::is_bedrock(&i.inst.loader);
            let sz = egui::vec2(bwid, 32.0);
            ui.spacing_mut().item_spacing = egui::vec2(gap, gap);
            ui.horizontal(|ui| {
                if btn_small(ui, "Console", Kind::Ghost, true, sz).clicked() {
                    out = Some(CardAction::Console(id.clone()));
                }
                if btn_small(ui, "Mods", Kind::Ghost, modable, sz).clicked() {
                    out = Some(CardAction::Mods(id.clone()));
                }
                // Bedrock's files belong to Windows: no folder, options or copies
                if btn_small(ui, "Folder", Kind::Ghost, !bedrock, sz).clicked() {
                    out = Some(CardAction::Folder(id.clone()));
                }
            });
            ui.horizontal(|ui| {
                if btn_small(ui, "Options", Kind::Ghost, idle && !bedrock, sz).clicked() {
                    out = Some(CardAction::Options(i.clone()));
                }
                if btn_small(ui, "Duplicate", Kind::Ghost, idle && !bedrock, sz).clicked() {
                    out = Some(CardAction::Duplicate(id.clone()));
                }
                if btn_small(ui, "Delete", Kind::Danger, true, sz).clicked() {
                    out = Some(CardAction::Delete(id.clone(), i.inst.name.clone()));
                }
            });
        });
    let _ = cx;
    out
}

/// The name of this computer's system, for messages.
fn os_label() -> &'static str {
    match std::env::consts::OS {
        "windows" => "Windows",
        "macos" => "macOS",
        _ => "Linux",
    }
}

fn open_console(cx: &mut Cx, id: &str) {
    cx.st.console_id = id.to_string();
    cx.h.set_console(id);
    cx.st.view = View::Console;
}

fn apply(cx: &mut Cx, a: CardAction) {
    let h = cx.h;
    match a {
        CardAction::Play(id) => {
            if cx.snap.settings.console_on_launch {
                open_console(cx, &id);
            }
            h.act(move |app| app.start_job(&id, true));
        }
        CardAction::Install(id) => h.act(move |app| app.start_job(&id, false)),
        CardAction::Stop(id) => h.act(move |app| {
            app.stop(&id);
            Ok(())
        }),
        CardAction::Console(id) => open_console(cx, &id),
        CardAction::Mods(id) => mods_view::open_mods(cx, Some(id)),
        CardAction::Folder(id) => h.act(move |app| app.open_game_folder(&id)),
        CardAction::Options(i) => cx.st.edit = Some(EditState::new(&i)),
        CardAction::Duplicate(id) => h.act(move |app| {
            app.duplicate_instance(&id)?;
            Ok(())
        }),
        CardAction::Delete(id, name) => {
            let bedrock = cx.snap.instances.iter().any(|i| i.inst.id == id && crate::bedrock::is_bedrock(&i.inst.loader));
            cx.st.confirm = Some(ConfirmDlg {
                title: "Delete instance".into(),
                msg: if bedrock {
                    format!("Remove {:?} from Blitz? The game and its worlds stay on this PC.", name)
                } else {
                    format!("Delete {:?} and all its worlds? This cannot be undone.", name)
                },
                ok: "Delete".into(),
                danger: true,
                action: ConfirmAction::DeleteInstance(id),
            });
        }
    }
}

/* ------------------------------------------------------------------ */
/* Console                                                             */
/* ------------------------------------------------------------------ */

pub fn draw_console(ui: &mut Ui, cx: &mut Cx) {
    let h = cx.h;
    let inst = cx.snap.instances.iter().chain(cx.snap.client.iter()).find(|i| i.inst.id == cx.st.console_id).cloned();
    let Some(inst) = inst else {
        cx.st.view = View::Library;
        return;
    };
    let mut back = false;
    let mut toggle = false;
    ui.horizontal(|ui| {
        if btn(ui, "< Back", Kind::Ghost, true, egui::vec2(88.0, 40.0)).clicked() {
            back = true;
        }
        ui.label(bold(inst.inst.name.clone(), 20.0));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let (label, kind) = match inst.status.state.as_str() {
                "running" => ("Stop", Kind::Stop),
                "installing" => ("Installing…", Kind::Primary),
                _ => ("Play", Kind::Primary),
            };
            if btn(ui, label, kind, inst.status.state != "installing", egui::vec2(150.0, 44.0)).clicked() {
                toggle = true;
            }
        });
    });
    if inst.status.state == "installing" {
        progress(ui, inst.status.done, inst.status.total);
        ui.label(reg(prog_text(&inst), 12.0).color(MUTED()));
    }
    if !inst.status.err.is_empty() {
        ui.label(reg(inst.status.err.clone(), 12.5).color(DANGER()));
    }
    // what to show: the game's own output, the launcher's network traffic, and the game's own connections
    ui.horizontal(|ui| {
        let (g, n, c) = &mut cx.st.console_show;
        ui.checkbox(g, reg("Game output", 13.0));
        ui.checkbox(n, reg("Launcher network traffic", 13.0)).on_hover_text("Every request the launcher sends and every answer it gets, with where it goes (secrets are hidden)");
        ui.checkbox(c, reg("Game connections", 13.0)).on_hover_text("The connections the running game opens and closes, and where they lead");
    });
    let (show_game, show_net, show_conn) = cx.st.console_show;
    egui::Frame::none()
        .fill(alpha(FIELD_BG(), 0.85))
        .rounding(14.0)
        .stroke(Stroke::new(1.0_f32, LINE()))
        .inner_margin(Margin::same(14.0))
        .show(ui, |ui| {
            ui.set_min_height((ui.available_height() - 28.0).max(120.0));
            ui.set_width(ui.available_width());
            let s = h.sh.lock().unwrap();
            if s.logs.is_empty() {
                ui.label(reg("Nothing yet. Press Play to start the game; its output and network traffic show up here.", 13.0).color(MUTED()));
            }
            let shown: Vec<usize> = (0..s.logs.len())
                .filter(|&k| {
                    let l = &s.logs[k];
                    if l.contains("[net game]") {
                        show_conn
                    } else if crate::netlog::is_net_line(l) {
                        show_net
                    } else {
                        show_game
                    }
                })
                .collect();
            ui.spacing_mut().item_spacing.y = 2.0;
            egui::ScrollArea::both().auto_shrink([false, false]).stick_to_bottom(true).show_rows(ui, 16.0, shown.len(), |ui, range| {
                for k in range {
                    let l = s.logs[shown[k]].replace('\t', "    ");
                    let low = l.to_lowercase();
                    let col = if l.contains("[net out]") {
                        ACCENT()
                    } else if l.contains("[net in ]") {
                        // 4xx and 5xx answers stand out
                        if l.contains("[net in ] 4") || l.contains("[net in ] 5") { AMBER() } else { GREEN() }
                    } else if l.contains("[net err]") {
                        DANGER()
                    } else if l.contains("[net game]") {
                        BLUE()
                    } else if low.contains("error") || low.contains("exception") || low.contains("fatal") {
                        DANGER()
                    } else if low.contains("warn") {
                        AMBER()
                    } else {
                        soft_text()
                    };
                    ui.add(egui::Label::new(mono(l, 12.0).color(col)).wrap_mode(egui::TextWrapMode::Extend));
                }
            });
        });
    if back {
        // the client's log opens from client mode, so Back returns there
        cx.st.view = cx.st.console_from.take().unwrap_or(if cx.st.mode == super::Mode::Client { View::Client } else { View::Library });
        cx.st.console_id.clear();
        h.set_console("");
    }
    if toggle {
        let id = inst.inst.id.clone();
        if inst.status.state == "running" {
            h.act(move |app| {
                app.stop(&id);
                Ok(())
            });
        } else {
            h.act(move |app| app.start_job(&id, true));
        }
    }
}
