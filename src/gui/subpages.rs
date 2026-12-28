//! Settings > Launcher and Settings > Client: each opens to two cards, General and Performance.

use eframe::egui::{self, Painter, Pos2, Stroke, Ui};

use super::theme::*;
use super::widgets::*;
use super::{Cx, View};

/// Where the person is inside Launcher or Client settings.
#[derive(Clone, Copy, PartialEq)]
pub enum Sub {
    /// The two cards.
    Home,
    General,
    Performance,
}

const PAGES: [Sub; 2] = [Sub::General, Sub::Performance];

#[derive(Clone, Copy, PartialEq)]
enum Which {
    Launcher,
    Client,
}

impl Sub {
    fn title(self) -> &'static str {
        match self {
            Sub::Home => "",
            Sub::General => "General",
            Sub::Performance => "Performance",
        }
    }

    fn blurb(self, w: Which) -> &'static str {
        match (self, w) {
            (Sub::General, Which::Launcher) => "The game log for your Library games.",
            (Sub::Performance, Which::Launcher) => "Memory, Java and the game window for the games you make.",
            (Sub::General, Which::Client) => "The game log for the Blitz Client.",
            (Sub::Performance, Which::Client) => "Memory, Java and the game window for the Blitz Client.",
            (Sub::Home, _) => "",
        }
    }
}

fn icon(p: &Painter, sub: Sub, at: Pos2) {
    let st = Stroke::new(1.8_f32, ACCENT());
    match sub {
        Sub::Performance => {
            // a gauge: an open ring with a needle
            let c = at + egui::vec2(12.0, 14.0);
            let pts: Vec<Pos2> = (0..=20)
                .map(|i| {
                    let a = std::f32::consts::PI * (0.8 + 1.4 * i as f32 / 20.0);
                    c + egui::vec2(a.cos(), a.sin()) * 10.0
                })
                .collect();
            p.add(egui::Shape::line(pts, st));
            p.line_segment([c, c + egui::vec2(5.0, -6.0)], st);
            p.circle_filled(c, 2.0, ACCENT());
        }
        _ => super::draw_icon(p, "settings", at.x + 2.0, at.y + 2.0, ACCENT()),
    }
}

pub fn draw_launcher(ui: &mut Ui, cx: &mut Cx, pw: f32) {
    draw(ui, cx, pw, Which::Launcher);
}

pub fn draw_client(ui: &mut Ui, cx: &mut Cx, pw: f32) {
    draw(ui, cx, pw, Which::Client);
}

fn draw(ui: &mut Ui, cx: &mut Cx, pw: f32, w: Which) {
    let (name, blurb) = match w {
        Which::Launcher => ("Launcher", "How Blitz itself behaves."),
        Which::Client => ("Client", "The in-game Blitz Client."),
    };
    let cur = match w {
        Which::Launcher => cx.st.set.launcher_sub,
        Which::Client => cx.st.set.client_sub,
    };
    let set_sub = |cx: &mut Cx, s: Sub| match w {
        Which::Launcher => cx.st.set.launcher_sub = s,
        Which::Client => cx.st.set.client_sub = s,
    };
    if cur != Sub::Home {
        if btn_small(ui, &format!("‹  {}", name), Kind::Ghost, true, egui::vec2(130.0, 30.0)).clicked() {
            set_sub(cx, Sub::Home);
        }
        ui.add_space(4.0);
        page_header(ui, cur.title(), cur.blurb(w));
    } else {
        page_header(ui, name, blurb);
    }
    match (cur, w) {
        (Sub::Home, _) => {
            for (i, page) in PAGES.iter().enumerate() {
                if nav_card(ui, pw, ("settings_sub_card", name, i), page.title(), page.blurb(w), |p, pos| icon(p, *page, pos)) {
                    set_sub(cx, *page);
                }
            }
        }
        (Sub::General, Which::Launcher) => launcher_general(ui, cx, pw),
        (Sub::Performance, Which::Launcher) => launcher_performance(ui, cx, pw),
        (Sub::General, Which::Client) => client_general(ui, cx, pw),
        (Sub::Performance, Which::Client) => client_performance(ui, cx, pw),
    }
}

/// Save one launcher-wide setting right away (the switches work like Easy account switching: no Save needed).
fn save_now(cx: &mut Cx, f: impl FnOnce(&mut crate::app::Settings)) {
    let mut req = cx.snap.settings.clone();
    f(&mut req);
    cx.h.spawn(move |h| {
        h.report(h.app.update_settings(req), "Saved");
        h.refresh();
    });
}

fn game_window_panel(ui: &mut Ui, pw: f32, w: &mut String, h: &mut String, full: &mut bool, hint_text: &str) {
    panel(ui, pw, false, |ui| {
        panel_title(ui, "Game window", false);
        hint(ui, hint_text);
        ui.horizontal(|ui| {
            let fw = (pw - 42.0 - 14.0) / 2.0;
            ui.vertical(|ui| {
                label(ui, "Width");
                num_field(ui, w, "auto", fw);
            });
            ui.vertical(|ui| {
                label(ui, "Height");
                num_field(ui, h, "auto", fw);
            });
        });
        ui.checkbox(full, reg("Start the game in fullscreen", 14.0));
    });
}

fn launcher_general(ui: &mut Ui, cx: &mut Cx, pw: f32) {
    let mut flipped = false;
    let s = &mut cx.st.set;
    panel(ui, pw, false, |ui| {
        panel_title(ui, "Game log", false);
        flipped = switch(ui, &mut s.console, "Open the game log whenever I press Play");
        hint(ui, "Off by default. This is for the games in your Library; the Blitz Client has its own switch.");
    });
    if flipped {
        let v = cx.st.set.console;
        save_now(cx, |r| r.console_on_launch = v);
    }
}

fn launcher_performance(ui: &mut Ui, cx: &mut Cx, pw: f32) {
    let s = &mut cx.st.set;
    panel(ui, pw, false, |ui| {
        panel_title(ui, "Memory", false);
        label(ui, "Default memory for new instances");
        memory_picker(ui, &mut s.mem, pw - 42.0);
    });
    ui.add_space(8.0);
    panel(ui, pw, false, |ui| {
        panel_title(ui, "Java", false);
        hint(ui, "Leave empty and Blitz downloads the right Java for each Minecraft version automatically.");
        label(ui, "Custom Java path (optional)");
        field(ui, &mut s.java, "automatic", pw - 42.0);
        label(ui, "Extra Java options for every instance (optional)");
        field(ui, &mut s.jvm, "-XX:+UseG1GC", pw - 42.0);
    });
    ui.add_space(8.0);
    game_window_panel(ui, pw, &mut s.w, &mut s.h, &mut s.full, "Default size for every instance. An instance's own Options can override it.");
}

fn client_general(ui: &mut Ui, cx: &mut Cx, pw: f32) {
    let mut flipped = false;
    let s = &mut cx.st.set;
    panel(ui, pw, false, |ui| {
        panel_title(ui, "Game log", false);
        flipped = switch(ui, &mut s.client_console, "Open the game log whenever I press Play");
        hint(ui, "Off by default. This is only for the Blitz Client; the Launcher has its own switch.");
    });
    ui.add_space(8.0);
    panel(ui, pw, false, |ui| {
        panel_title(ui, "Switching modes", false);
        hint(ui, "Client mode swaps the launcher for the in-game Blitz Client. Switch between the two with the Launcher / Client toggle at the top of the main sidebar, or press Ctrl+M. To start the client when the device turns on, use General in the main settings list.");
    });
    if flipped {
        let v = cx.st.set.client_console;
        save_now(cx, |r| r.client_console_on_launch = v);
    }
}

fn client_performance(ui: &mut Ui, cx: &mut Cx, pw: f32) {
    let client = cx.snap.instances.iter().find(|i| crate::blitzclient::is_client_instance(&i.inst)).map(|i| i.inst.clone());
    let Some(inst) = client else {
        panel(ui, pw, false, |ui| {
            panel_title(ui, "Blitz Client", false);
            hint(ui, "The Blitz Client has not been installed yet. Press Play in client mode once; then you can tune its memory and Java here.");
            if btn(ui, "Go to the client", Kind::Primary, true, egui::vec2(180.0, 40.0)).clicked() {
                cx.st.view = View::Client;
            }
        });
        return;
    };
    // load the client's current values the first time (and whenever it is another instance)
    if cx.st.set.cli_for != inst.id {
        cx.st.set.cli_for = inst.id.clone();
        cx.st.set.cli_mem = inst.memory_mb;
        cx.st.set.cli_jvm = inst.jvm_args.clone();
        cx.st.set.cli_w = if inst.width > 0 { inst.width.to_string() } else { String::new() };
        cx.st.set.cli_h = if inst.height > 0 { inst.height.to_string() } else { String::new() };
        cx.st.set.cli_full = inst.fullscreen;
    }
    let mut apply = false;
    let s = &mut cx.st.set;
    panel(ui, pw, false, |ui| {
        panel_title(ui, "Memory", false);
        hint(ui, "How much memory the Blitz Client may use. These settings belong to the client only.");
        memory_picker(ui, &mut s.cli_mem, pw - 42.0);
    });
    ui.add_space(8.0);
    panel(ui, pw, false, |ui| {
        panel_title(ui, "Java", false);
        label(ui, "Extra Java options (optional)");
        field(ui, &mut s.cli_jvm, "-XX:+UseG1GC", pw - 42.0);
        hint(ui, "The Blitz Client always uses its own automatic Java. Nothing from the Launcher's Java settings reaches it.");
    });
    ui.add_space(8.0);
    game_window_panel(ui, pw, &mut s.cli_w, &mut s.cli_h, &mut s.cli_full, "The size of the Blitz Client's window. Leave both empty for the game's default.");
    ui.add_space(8.0);
    panel(ui, pw, false, |ui| {
        if btn(ui, "Apply to the Blitz Client", Kind::Primary, true, egui::vec2(230.0, 42.0)).clicked() {
            apply = true;
        }
        hint(ui, "These settings belong to the Blitz Client only. They take effect the next time it starts; close the game first if it is running.");
    });
    if apply {
        let (id, name, mem, jvm) = (inst.id.clone(), inst.name.clone(), s.cli_mem, s.cli_jvm.clone());
        let w = s.cli_w.trim().parse::<i64>().unwrap_or(0);
        let h = s.cli_h.trim().parse::<i64>().unwrap_or(0);
        let full = s.cli_full;
        cx.h.spawn(move |h2| {
            h2.report(h2.app.update_instance(&id, &name, mem, &jvm, w, h, full).map(|_| ()), "Client settings applied");
            h2.refresh();
        });
    }
}
