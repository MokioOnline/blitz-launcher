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
            (Sub::General, Which::Launcher) => "The game log and the size of the game window.",
            (Sub::Performance, Which::Launcher) => "Memory and Java for the games you make.",
            (Sub::General, Which::Client) => "Starting the Blitz Client.",
            (Sub::Performance, Which::Client) => "Memory and Java for the Blitz Client.",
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

fn launcher_general(ui: &mut Ui, cx: &mut Cx, pw: f32) {
    let s = &mut cx.st.set;
    panel(ui, pw, false, |ui| {
        panel_title(ui, "When you play", false);
        ui.checkbox(&mut s.console, reg("Open the game log when I press Play", 14.0));
    });
    ui.add_space(8.0);
    panel(ui, pw, false, |ui| {
        panel_title(ui, "Game window", false);
        hint(ui, "Default size for every instance. An instance's own Options can override it.");
        ui.horizontal(|ui| {
            let fw = (pw - 42.0 - 14.0) / 2.0;
            ui.vertical(|ui| {
                label(ui, "Width");
                num_field(ui, &mut s.w, "auto", fw);
            });
            ui.vertical(|ui| {
                label(ui, "Height");
                num_field(ui, &mut s.h, "auto", fw);
            });
        });
        ui.checkbox(&mut s.full, reg("Start the game in fullscreen", 14.0));
    });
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
}

fn client_general(ui: &mut Ui, cx: &mut Cx, pw: f32) {
    let s = &mut cx.st.set;
    panel(ui, pw, false, |ui| {
        panel_title(ui, "Starting", false);
        ui.checkbox(&mut s.auto_play_client, reg("Start the Blitz Client as soon as Blitz opens", 14.0));
        hint(
            ui,
            "Blitz opens in client mode, uses your saved sign-in, downloads the right Java and Minecraft files for this computer (Windows or Linux) if they are missing, and starts the game. You only sign in with Microsoft once, the first time. Press Save to apply.",
        );
    });
    ui.add_space(8.0);
    panel(ui, pw, false, |ui| {
        panel_title(ui, "Switching modes", false);
        hint(ui, "Client mode swaps the launcher for the in-game Blitz Client. Switch between the two with the Launcher / Client toggle at the top of the main sidebar, or press Ctrl+M.");
    });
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
        ui.add_space(4.0);
        if btn(ui, "Apply to the Blitz Client", Kind::Primary, true, egui::vec2(230.0, 42.0)).clicked() {
            apply = true;
        }
        hint(ui, "Takes effect the next time the client starts. Close the game first if it is running.");
    });
    if apply {
        let (id, name, mem, jvm) = (inst.id.clone(), inst.name.clone(), s.cli_mem, s.cli_jvm.clone());
        let (w, h, full) = (inst.width, inst.height, inst.fullscreen);
        cx.h.spawn(move |h2| {
            h2.report(h2.app.update_instance(&id, &name, mem, &jvm, w, h, full).map(|_| ()), "Client settings applied");
            h2.refresh();
        });
    }
}
