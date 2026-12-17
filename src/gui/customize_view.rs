//! Settings > Customize: a landing page that leads deeper into Appearance and Layouts.

use eframe::egui::{self, Align2, Id, Rect, Sense, Stroke, Ui};

use super::theme::*;
use super::widgets::*;
use super::Cx;

/// Where the person is inside Customize.
#[derive(Clone, Copy, PartialEq)]
pub enum Page {
    /// The two cards.
    Home,
    Appearance,
    Layouts,
}

const PAGES: [Page; 2] = [Page::Appearance, Page::Layouts];

impl Page {
    fn title(self) -> &'static str {
        match self {
            Page::Home => "Customize",
            Page::Appearance => "Appearance",
            Page::Layouts => "Layouts",
        }
    }

    fn blurb(self) -> &'static str {
        match self {
            Page::Home => "Make Blitz look and feel the way you like.",
            Page::Appearance => "Colours, themes and how Blitz looks.",
            Page::Layouts => "Where things sit in the launcher and the client.",
        }
    }
}

/// A 24px icon with its top-left corner at `(x, y)`.
fn page_icon(p: &egui::Painter, page: Page, x: f32, y: f32, col: egui::Color32) {
    let st = Stroke::new(1.8_f32, col);
    let at = |a: f32, b: f32| egui::pos2(x + a, y + b);
    match page {
        Page::Appearance => {
            // a palette: round body with paint dots
            p.circle_stroke(at(12.0, 12.0), 10.0, st);
            for (a, b) in [(8.0, 10.0), (12.5, 7.0), (17.0, 10.5), (8.5, 15.5)] {
                p.circle_filled(at(a, b), 1.6, col);
            }
        }
        _ => {
            // a window split into panels
            p.rect_stroke(Rect::from_min_size(at(2.0, 3.0), egui::vec2(20.0, 18.0)), 3.0, st);
            p.line_segment([at(9.0, 3.0), at(9.0, 21.0)], st);
            p.line_segment([at(9.0, 12.0), at(22.0, 12.0)], st);
        }
    }
}

pub fn draw(ui: &mut Ui, cx: &mut Cx, pw: f32) {
    let page = cx.st.set.custom;
    let editing = page == Page::Appearance && super::appearance_view::in_editor(cx);
    if page != Page::Home {
        let label = if editing { "‹  Appearance" } else { "‹  Customize" };
        if btn_small(ui, label, Kind::Ghost, true, egui::vec2(130.0, 30.0)).clicked() {
            if editing {
                super::appearance_view::close_editor(cx);
            } else {
                cx.st.set.custom = Page::Home;
            }
        }
        ui.add_space(4.0);
    }
    if editing {
        page_header(ui, "Edit theme", "Change any colour. The whole app updates as you go.");
    } else {
        page_header(ui, page.title(), page.blurb());
    }
    match page {
        Page::Home => home(ui, cx, pw),
        Page::Appearance => super::appearance_view::draw(ui, cx, pw),
        Page::Layouts => layouts(ui, pw),
    }
}

fn home(ui: &mut Ui, cx: &mut Cx, pw: f32) {
    for (i, page) in PAGES.iter().enumerate() {
        let (r, _) = ui.allocate_exact_size(egui::vec2(pw, 88.0), Sense::hover());
        let resp = ui.interact(r, Id::new(("customize_card", i)), Sense::click());
        let hot = resp.hovered();
        let p = ui.painter();
        p.rect_filled(r, 18.0, if hot { PANEL2() } else { PANEL() });
        p.rect_stroke(r, 18.0, Stroke::new(1.0_f32, if hot { line_hot() } else { LINE() }));
        let ib = Rect::from_min_size(egui::pos2(r.left() + 20.0, r.center().y - 25.0), egui::vec2(50.0, 50.0));
        p.rect_filled(ib, 14.0, alpha(VIOLET(), 0.16));
        page_icon(p, *page, ib.center().x - 12.0, ib.center().y - 12.0, ACCENT());
        p.text(egui::pos2(ib.right() + 18.0, r.center().y - 11.0), Align2::LEFT_CENTER, page.title(), font_bold(17.0), TEXT());
        p.text(egui::pos2(ib.right() + 18.0, r.center().y + 12.0), Align2::LEFT_CENTER, page.blurb(), font_reg(13.0), MUTED());
        // an arrow that says "go deeper"
        let c = egui::pos2(r.right() - 28.0, r.center().y);
        let st = Stroke::new(2.0_f32, if hot { TEXT() } else { MUTED() });
        p.line_segment([c + egui::vec2(-3.0, -6.0), c + egui::vec2(3.0, 0.0)], st);
        p.line_segment([c + egui::vec2(3.0, 0.0), c + egui::vec2(-3.0, 6.0)], st);
        if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
            cx.st.set.custom = *page;
        }
        ui.add_space(2.0);
    }
}

fn layouts(ui: &mut Ui, pw: f32) {
    panel(ui, pw, false, |ui| {
        panel_title(ui, "Layouts", false);
        hint(ui, "Blitz has one layout for now. Ways to rearrange the launcher and the client will be added here.");
    });
}
