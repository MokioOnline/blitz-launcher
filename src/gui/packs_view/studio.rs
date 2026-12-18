//! The painting studio: tools, canvas, colours and animation for one open texture.
//!
//! Layout (left to right): tool rail, canvas, side panel. A header sits on top and the animation
//! timeline underneath. The pixel work itself lives in `doc.rs`.

use eframe::egui::{
    self, pos2, vec2, Align, Color32, CursorIcon, Frame, Key, Layout, Margin, PointerButton, Pos2, Rect, Sense, Stroke, TextureHandle, Ui, Vec2,
};

use super::doc::{scale, shape_points, Doc, Px, SelGeom, Tool, CLEAR};
use std::sync::Mutex;
use super::paint::*;
use crate::gui::theme::*;
use crate::gui::widgets::*;
use crate::packs::RESOLUTIONS;

const TOOLS: [(Tool, &str, &str); 8] = [
    (Tool::Pencil, "Pencil", "B"),
    (Tool::Eraser, "Eraser", "E"),
    (Tool::Fill, "Fill", "G"),
    (Tool::Picker, "Colour picker", "I"),
    (Tool::Line, "Line", "L"),
    (Tool::Rect, "Box", "R"),
    (Tool::Select, "Select, move and turn", "M"),
    (Tool::Hand, "Move the view", "H or hold Space"),
];

/// The copied picture. It lives outside any one texture so it can be pasted into another.
#[derive(Clone)]
struct Clip {
    w: usize,
    h: usize,
    /// Width of the texture it was copied from, to keep its size in proportion when pasted.
    from_w: usize,
    /// A whole texture (pasting replaces) rather than a selected piece (pasting lays over).
    whole: bool,
    pix: Vec<u8>,
}

static CLIP: Mutex<Option<Clip>> = Mutex::new(None);

fn clip_get() -> Option<Clip> {
    CLIP.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

fn clip_has() -> bool {
    CLIP.lock().unwrap_or_else(|e| e.into_inner()).is_some()
}

/// What the mouse is doing with the selection right now.
#[derive(Clone, Copy, PartialEq)]
enum SelDrag {
    None,
    /// Drawing a new box: where it started and where the pointer is.
    Marquee((i32, i32), (i32, i32)),
    /// Moving the pixels: the pixel the pointer was last over.
    Move((i32, i32)),
    /// Turning them: the gap between the pointer's direction and the angle when grabbed.
    Turn(f32),
}

/// How far above the box the turn handle floats, in screen pixels.
const HANDLE_GAP: f32 = 22.0;

/// What the studio asks its owner to do (saving needs the pack, so the owner does it).
#[derive(Default)]
pub struct Out {
    pub save: bool,
    pub close: bool,
    pub toggle_browser: bool,
    pub pick_picture: bool,
}

pub struct Studio {
    pub rel: String,
    pub doc: Doc,
    tool: Tool,
    /// The paint colour, kept as plain RGBA so nothing is lost to rounding.
    color: Px,
    hex: String,
    recent: Vec<Px>,
    palette: Vec<Px>,
    /// Open/closed state of the side panel sections: wheel, brush, adjust, size and view, selection.
    sec: [bool; 5],
    /// When the colour code was last copied (egui time), for the "Copied" label.
    copied: f64,
    grid: bool,
    filled: bool,
    side_open: bool,
    zoom: f32,
    pan: Vec2,
    fit: bool,
    scroll: f32,
    ftex: Vec<Option<(u64, TextureHandle)>>,
    stroking: bool,
    last: Option<(i32, i32)>,
    shape: Option<((i32, i32), (i32, i32))>,
    sel_drag: SelDrag,
    /// The animation preview fills the window; and whether we also made the window full screen.
    full_preview: bool,
    os_full: bool,
    playing: bool,
    onion: bool,
}

fn hex_of(c: Px) -> String {
    let [r, g, b, a] = c;
    if a == 255 {
        format!("#{:02X}{:02X}{:02X}", r, g, b)
    } else {
        format!("#{:02X}{:02X}{:02X}{:02X}", r, g, b, a)
    }
}

/// Reads `#RGB`, `#RGBA`, `#RRGGBB` or `#RRGGBBAA` (the # is optional, spaces are ignored).
fn parse_hex(s: &str) -> Option<Px> {
    let t: String = s.trim().trim_start_matches('#').chars().filter(|c| !c.is_whitespace()).collect();
    if !t.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let digits: Vec<u8> = t.chars().map(|c| c.to_digit(16).unwrap_or(0) as u8).collect();
    match digits.len() {
        3 | 4 => {
            let d = |i: usize| digits[i] * 17;
            Some([d(0), d(1), d(2), if digits.len() == 4 { d(3) } else { 255 }])
        }
        6 | 8 => {
            let d = |i: usize| digits[i] * 16 + digits[i + 1];
            Some([d(0), d(2), d(4), if digits.len() == 8 { d(6) } else { 255 }])
        }
        _ => None,
    }
}

impl Studio {
    pub fn new(rel: String, doc: Doc) -> Studio {
        let palette: Vec<Px> = doc.palette(14);
        let color = palette.first().copied().unwrap_or([0x8b, 0x5c, 0xf6, 255]);
        let playing = doc.is_animated();
        Studio {
            rel,
            doc,
            tool: Tool::Pencil,
            color,
            hex: hex_of(color),
            recent: Vec::new(),
            palette,
            sec: [false, true, true, false, true],
            copied: -10.0,
            grid: true,
            filled: false,
            side_open: true,
            zoom: 8.0,
            pan: Vec2::ZERO,
            fit: true,
            scroll: 0.0,
            ftex: Vec::new(),
            stroking: false,
            last: None,
            shape: None,
            sel_drag: SelDrag::None,
            full_preview: false,
            os_full: false,
            playing,
            onion: false,
        }
    }

    pub fn unsaved(&self) -> bool {
        self.doc.changed
    }

    fn set_color(&mut self, c: Px) {
        self.color = c;
        self.hex = hex_of(c);
    }

    /// Use the colour of a pixel. See-through pixels are ignored: painting with them would
    /// look like the brush stopped working.
    fn pick_from(&mut self, x: i32, y: i32) {
        let c = self.doc.px(x, y);
        if c[3] > 0 {
            self.set_color(c);
        }
    }

    /// Copy the selection (or the whole texture); with `cut` also remove it.
    fn copy_pixels(&mut self, ctx: &egui::Context, cut: bool) {
        let Some((w, h, pix, whole)) = self.doc.copy_source() else { return };
        *CLIP.lock().unwrap_or_else(|e| e.into_inner()) = Some(Clip { w, h, from_w: self.doc.w, whole, pix });
        // also put plain text on the system clipboard, so a paste does not mistake an old colour
        // code that is still there for what the person wants
        ctx.copy_text(format!("Blitz texture {}x{}", w, h));
        if cut {
            if whole {
                self.doc.clear_frame();
            } else {
                self.doc.sel_delete();
            }
        }
    }

    /// Paste the copied picture as a floating selection, scaled to this texture's resolution.
    fn paste_pixels(&mut self) {
        let Some(c) = clip_get() else { return };
        let (mut w, mut h, mut pix) = (c.w, c.h, c.pix);
        if c.from_w > 0 && c.from_w != self.doc.w {
            let nw = (w * self.doc.w / c.from_w).max(1);
            let nh = (h * self.doc.w / c.from_w).max(1);
            pix = scale(&pix, w, h, nw, nh);
            w = nw;
            h = nh;
        }
        self.doc.paste(w, h, pix, c.whole);
        self.tool = Tool::Select;
        self.sel_drag = SelDrag::None;
    }

    fn copy_color(&mut self, ctx: &egui::Context) {
        ctx.copy_text(hex_of(self.color));
        self.copied = ctx.input(|i| i.time);
    }

    fn close_full(&mut self, ctx: &egui::Context) {
        self.full_preview = false;
        if self.os_full {
            ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(false));
            self.os_full = false;
        }
    }

    fn remember(&mut self) {
        if !self.recent.contains(&self.color) {
            self.recent.insert(0, self.color);
            self.recent.truncate(10);
        }
    }

    /// Zoom one step, keeping the point under `anchor` where it is.
    fn zoom_by(&mut self, up: bool, anchor: Pos2, centre: Pos2) {
        let z = self.zoom;
        let z2 = if up { (z * 1.25).ceil() } else { (z / 1.25).floor() };
        let z2 = z2.clamp(1.0, 64.0);
        if z2 == z {
            return;
        }
        let rel = (anchor - (centre + self.pan)) / z;
        self.pan = anchor - centre - rel * z2;
        self.zoom = z2;
        self.fit = false;
    }

    /// Keep one picture per frame up to date.
    fn sync_tex(&mut self, ctx: &egui::Context) {
        let n = self.doc.frames.len();
        if self.ftex.len() != n {
            self.ftex = (0..n).map(|_| None).collect();
        }
        for i in 0..n {
            let rev = self.doc.rev[i];
            let stale = match &self.ftex[i] {
                Some((r, _)) => *r != rev,
                None => true,
            };
            if !stale {
                continue;
            }
            let img = egui::ColorImage::from_rgba_unmultiplied([self.doc.w, self.doc.h], &self.doc.frames[i]);
            match self.ftex[i].as_mut() {
                Some((r, t)) => {
                    t.set(img, egui::TextureOptions::NEAREST);
                    *r = rev;
                }
                None => {
                    let t = ctx.load_texture(format!("pk-frame-{}", i), img, egui::TextureOptions::NEAREST);
                    self.ftex[i] = Some((rev, t));
                }
            }
        }
    }

    fn tex(&self, i: usize) -> Option<&TextureHandle> {
        match self.ftex.get(i) {
            Some(Some((_, t))) => Some(t),
            _ => None,
        }
    }
}

/* ------------------------------------------------------------------ */
/* Page                                                                 */
/* ------------------------------------------------------------------ */

pub fn draw(ui: &mut Ui, st: &mut Studio, browser_open: bool) -> Out {
    let ctx = ui.ctx().clone();
    let mut out = Out::default();
    st.sync_tex(&ctx);
    shortcuts(&ctx, st, &mut out);

    let total = ui.available_width();
    // the side panel shrinks before the canvas gets cramped
    let side_w = if total >= 900.0 {
        300.0
    } else if total >= 700.0 {
        260.0
    } else {
        232.0
    };

    egui::TopBottomPanel::top("pk-ed-head")
        .frame(Frame::none().inner_margin(Margin { left: 0.0, right: 0.0, top: 0.0, bottom: 10.0 }))
        .show_separator_line(false)
        .show_inside(ui, |ui| header(ui, st, browser_open, &mut out));

    egui::TopBottomPanel::bottom("pk-ed-anim")
        .frame(Frame::none().inner_margin(Margin { left: 0.0, right: 0.0, top: 10.0, bottom: 0.0 }))
        .show_separator_line(false)
        .show_inside(ui, |ui| timeline(ui, st));

    egui::SidePanel::left("pk-ed-rail")
        .exact_width(70.0)
        .resizable(false)
        .show_separator_line(false)
        .frame(Frame::none().inner_margin(Margin { left: 0.0, right: 10.0, top: 0.0, bottom: 0.0 }))
        .show_inside(ui, |ui| rail(ui, st));

    if st.side_open {
        egui::SidePanel::right("pk-ed-side")
            .exact_width(side_w + 10.0)
            .resizable(false)
            .show_separator_line(false)
            .frame(Frame::none().inner_margin(Margin { left: 10.0, right: 0.0, top: 0.0, bottom: 0.0 }))
            .show_inside(ui, |ui| side(ui, st, &mut out));
    }

    egui::CentralPanel::default().frame(Frame::none()).show_inside(ui, |ui| canvas(ui, st));
    if st.full_preview && !st.doc.is_animated() {
        st.close_full(&ctx);
    }
    if st.full_preview {
        full_preview(&ctx, st);
    }
    out
}

fn shortcuts(ctx: &egui::Context, st: &mut Studio, out: &mut Out) {
    if ctx.wants_keyboard_input() {
        return;
    }
    if st.full_preview {
        if ctx.input(|i| i.key_pressed(Key::Escape)) {
            st.close_full(ctx);
        }
        if ctx.input(|i| i.key_pressed(Key::Space)) {
            st.playing = !st.playing;
        }
        return;
    }
    // Ctrl+C / Ctrl+X copy or cut the selection (the whole texture when nothing is selected);
    // Ctrl+V pastes it. A colour code on the clipboard (like #FF8800) still sets the colour.
    let events: Vec<egui::Event> = ctx.input(|i| i.events.clone());
    for e in events {
        match e {
            egui::Event::Copy => st.copy_pixels(ctx, false),
            egui::Event::Cut => st.copy_pixels(ctx, true),
            egui::Event::Paste(text) => {
                if let Some(c) = parse_hex(&text) {
                    st.set_color(c);
                } else {
                    st.paste_pixels();
                }
            }
            _ => {}
        }
    }
    let (cmd, shift) = ctx.input(|i| (i.modifiers.command, i.modifiers.shift));
    let pressed = |k: Key| ctx.input(|i| i.key_pressed(k));
    if cmd {
        if pressed(Key::Z) {
            if shift {
                st.doc.redo_step();
            } else {
                st.doc.undo_step();
            }
        }
        if pressed(Key::Y) {
            st.doc.redo_step();
        }
        if pressed(Key::S) {
            out.save = true;
        }
        if pressed(Key::A) {
            st.tool = Tool::Select;
            st.doc.select_all();
        }
        return;
    }
    for (k, t) in [
        (Key::B, Tool::Pencil),
        (Key::E, Tool::Eraser),
        (Key::G, Tool::Fill),
        (Key::I, Tool::Picker),
        (Key::L, Tool::Line),
        (Key::R, Tool::Rect),
        (Key::M, Tool::Select),
        (Key::H, Tool::Hand),
    ] {
        if pressed(k) {
            st.tool = t;
        }
    }
    if pressed(Key::OpenBracket) {
        st.doc.brush = st.doc.brush.saturating_sub(1).max(1);
    }
    if pressed(Key::CloseBracket) {
        st.doc.brush = (st.doc.brush + 1).min(16);
    }
    if pressed(Key::Escape) || pressed(Key::Enter) {
        st.shape = None;
        st.doc.deselect();
        st.sel_drag = SelDrag::None;
    }
    if st.doc.has_selection() {
        // arrow keys nudge the selected pixels by one
        for (k, dx, dy) in [(Key::ArrowLeft, -1, 0), (Key::ArrowRight, 1, 0), (Key::ArrowUp, 0, -1), (Key::ArrowDown, 0, 1)] {
            if pressed(k) {
                st.doc.sel_move(dx, dy);
            }
        }
        if pressed(Key::Delete) || pressed(Key::Backspace) {
            st.doc.sel_delete();
        }
    } else if pressed(Key::Delete) && st.doc.is_animated() {
        st.doc.delete_frame();
    }
}

/* ------------------------------------------------------------------ */
/* Header                                                               */
/* ------------------------------------------------------------------ */

fn header(ui: &mut Ui, st: &mut Studio, browser_open: bool, out: &mut Out) {
    card(Margin::symmetric(16.0, 10.0)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            let list_label = if browser_open { "Hide list" } else { "Show list" };
            if btn_small(ui, list_label, Kind::Ghost, true, vec2(92.0, 34.0)).on_hover_text("Show or hide the texture list").clicked() {
                out.toggle_browser = true;
            }
            ui.add_space(4.0);
            let name_w = (ui.available_width() - 372.0).max(60.0);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                let title = fit(ui, &pretty(&st.rel), font_bold(18.0), name_w);
                let frames = if st.doc.is_animated() { format!("  ·  {} frames", st.doc.frames.len()) } else { String::new() };
                let meta = format!("{}  ·  {} × {} px{}", st.rel, st.doc.w, st.doc.h, frames);
                let meta = fit(ui, &meta, font_reg(12.0), name_w);
                ui.label(bold(title, 18.0));
                ui.label(reg(meta, 12.0).color(MUTED()));
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if btn(ui, "Close", Kind::Ghost, true, vec2(74.0, 36.0)).clicked() {
                    out.close = true;
                }
                let changed = st.doc.changed;
                let kind = if changed { Kind::Primary } else { Kind::Ghost };
                if btn(ui, "Save", kind, changed, vec2(74.0, 36.0)).on_hover_text("Ctrl+S").clicked() {
                    out.save = true;
                }
                if changed {
                    tag(ui, "Unsaved", rgba(0xffc857, 0.16), AMBER());
                } else {
                    tag(ui, "Saved", rgba(0x59e0a0, 0.14), GREEN());
                }
                ui.add_space(6.0);
                if btn_small(ui, "Redo", Kind::Ghost, st.doc.can_redo(), vec2(56.0, 34.0)).on_hover_text("Ctrl+Shift+Z").clicked() {
                    st.doc.redo_step();
                }
                if btn_small(ui, "Undo", Kind::Ghost, st.doc.can_undo(), vec2(56.0, 34.0)).on_hover_text("Ctrl+Z").clicked() {
                    st.doc.undo_step();
                }
                let side_label = if st.side_open { "Hide panel" } else { "Colours" };
                if btn_small(ui, side_label, Kind::Ghost, true, vec2(92.0, 34.0)).on_hover_text("Show or hide colours and options").clicked() {
                    st.side_open = !st.side_open;
                }
            });
        });
    });
}

/* ------------------------------------------------------------------ */
/* Tool rail                                                            */
/* ------------------------------------------------------------------ */

fn rail(ui: &mut Ui, st: &mut Studio) {
    card(Margin::symmetric(7.0, 10.0)).show(ui, |ui| {
        ui.set_min_height(ui.available_height());
        ui.set_width(ui.available_width());
        egui::ScrollArea::vertical().id_salt("pk-rail").auto_shrink([false, false]).show(ui, |ui| {
            ui.spacing_mut().item_spacing = vec2(0.0, 6.0);
            for (tool, name, key) in TOOLS {
                if tool_button(ui, tool, st.tool == tool, name, key).clicked() {
                    st.tool = tool;
                }
            }
        });
    });
}

/* ------------------------------------------------------------------ */
/* Side panel: colour, brush, adjust                                    */
/* ------------------------------------------------------------------ */

/// A clickable section title with a chevron. The contents are drawn only while it is open.
fn section(ui: &mut Ui, open: &mut bool, title: &str, w: f32, add: impl FnOnce(&mut Ui)) {
    ui.separator();
    let (rect, resp) = ui.allocate_exact_size(vec2(w, 28.0), Sense::click());
    let hov = resp.hovered();
    ui.painter().text(pos2(rect.left(), rect.center().y), egui::Align2::LEFT_CENTER, title, font_bold(14.0), if hov { TEXT() } else { ACCENT() });
    let c = pos2(rect.right() - 8.0, rect.center().y);
    let pts = if *open { [c + vec2(-4.0, -2.0), c + vec2(0.0, 2.0), c + vec2(4.0, -2.0)] } else { [c + vec2(-2.0, -4.0), c + vec2(2.0, 0.0), c + vec2(-2.0, 4.0)] };
    let st = Stroke::new(1.8_f32, MUTED());
    ui.painter().line_segment([pts[0], pts[1]], st);
    ui.painter().line_segment([pts[1], pts[2]], st);
    if resp.on_hover_cursor(CursorIcon::PointingHand).clicked() {
        *open = !*open;
    }
    if *open {
        add(ui);
        ui.add_space(6.0);
    }
}

fn swatches(ui: &mut Ui, colors: &[Px], current: &mut Px) -> bool {
    let mut changed = false;
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(4.0, 4.0);
        for c in colors {
            let (r, resp) = ui.allocate_exact_size(vec2(24.0, 24.0), Sense::click());
            checker(ui.painter(), r, 6.0);
            ui.painter().rect_filled(r, 5.0, px_color(*c));
            let on = *current == *c;
            ui.painter().rect_stroke(r, 5.0, Stroke::new(if on { 2.0_f32 } else { 1.0_f32 }, if on { Color32::WHITE } else { LINE() }));
            if resp.on_hover_text(hex_of(*c)).on_hover_cursor(CursorIcon::PointingHand).clicked() {
                *current = *c;
                changed = true;
            }
        }
    });
    changed
}

fn side(ui: &mut Ui, st: &mut Studio, out: &mut Out) {
    card(Margin { left: 14.0, right: 10.0, top: 12.0, bottom: 8.0 }).show(ui, |ui| {
        ui.set_min_height(ui.available_height());
        ui.set_width(ui.available_width());
        let w = ui.available_width();
        // the colour you paint with stays in view; everything else scrolls
        colour_block(ui, st, w);
        egui::ScrollArea::vertical().id_salt("pk-side-scroll").auto_shrink([false, false]).show(ui, |ui| {
            let w = (w - 14.0).max(120.0); // room for the scroll bar
            ui.set_width(w);
            let mut open = st.sec;
            if st.tool == Tool::Select {
                section(ui, &mut open[4], "Selection", w, |ui| selection(ui, st, w));
            }
            section(ui, &mut open[0], "Colour wheel", w, |ui| wheel(ui, st, w));
            section(ui, &mut open[1], "Brush", w, |ui| brush(ui, st, w));
            section(ui, &mut open[2], "Adjust", w, |ui| adjust(ui, st, out, w));
            section(ui, &mut open[3], "Size and view", w, |ui| size_and_view(ui, st, w));
            st.sec = open;
        });
    });
}

fn colour_block(ui: &mut Ui, st: &mut Studio, w: f32) {
    let ctx = ui.ctx().clone();
    let now = ctx.input(|i| i.time);
    let just_copied = now - st.copied < 1.6;
    if just_copied {
        ctx.request_repaint_after(std::time::Duration::from_millis(200));
    }
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        // the swatch: click it to copy the code
        let (r, resp) = ui.allocate_exact_size(vec2(40.0, 40.0), Sense::click());
        checker(ui.painter(), r, 6.0);
        ui.painter().rect_filled(r, 10.0, px_color(st.color));
        ui.painter().rect_stroke(r, 10.0, Stroke::new(1.0_f32, LINE()));
        if resp.on_hover_text("Click to copy the colour code").on_hover_cursor(CursorIcon::PointingHand).clicked() {
            st.copy_color(&ctx);
        }
        let btn_w = 66.0;
        let field_w = (w - 40.0 - btn_w - 16.0).max(60.0);
        let id = egui::Id::new("pk-hex");
        if !ctx.memory(|m| m.has_focus(id)) {
            let h = hex_of(st.color);
            if st.hex != h {
                st.hex = h;
            }
        }
        let resp = ui.add(egui::TextEdit::singleline(&mut st.hex).id(id).desired_width(field_w).margin(vec2(8.0, 9.0)).font(egui::FontId::monospace(14.0)));
        if resp.changed() {
            if let Some(c) = parse_hex(&st.hex) {
                st.color = c;
            }
        }
        let label_t = if just_copied { "Copied" } else { "Copy" };
        if btn_small(ui, label_t, Kind::Ghost, true, vec2(btn_w, 36.0)).on_hover_text("Copy the colour code").clicked() {
            st.copy_color(&ctx);
        }
    });
    ui.add_space(6.0);
    if !st.palette.is_empty() {
        hint(ui, "From this texture");
        let pal = st.palette.clone();
        let mut c = st.color;
        if swatches(ui, &pal, &mut c) {
            st.set_color(c);
        }
    }
    if !st.recent.is_empty() {
        ui.add_space(4.0);
        hint(ui, "Recent");
        let rec = st.recent.clone();
        let mut c = st.color;
        if swatches(ui, &rec, &mut c) {
            st.set_color(c);
        }
    }
    ui.add_space(6.0);
}

fn wheel(ui: &mut Ui, st: &mut Studio, w: f32) {
    ui.spacing_mut().slider_width = (w - 16.0).clamp(100.0, 230.0);
    // work on a copy: the picker rewrites its colour every frame, which would round it
    let mut c = px_color(st.color);
    if egui::color_picker::color_picker_color32(ui, &mut c, egui::color_picker::Alpha::OnlyBlend) {
        st.set_color(color_px(c));
    }
}

fn selection(ui: &mut Ui, st: &mut Studio, w: f32) {
    ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
    let sz = vec2(((w - 8.0) / 2.0).floor(), 32.0);
    if !st.doc.has_selection() {
        hint(ui, "Drag a box over the pixels you want. Then drag inside the box to move them, or drag the round handle above it to turn them.");
        if btn_small(ui, "Select all", Kind::Ghost, true, sz).on_hover_text("Ctrl+A").clicked() {
            st.doc.select_all();
        }
        return;
    }
    ui.horizontal(|ui| {
        if btn_small(ui, "Turn left", Kind::Ghost, true, sz).on_hover_text("A quarter turn anticlockwise (90°)").clicked() {
            st.doc.sel_turn(-90.0);
        }
        if btn_small(ui, "Turn right", Kind::Ghost, true, sz).on_hover_text("A quarter turn clockwise (90°)").clicked() {
            st.doc.sel_turn(90.0);
        }
    });
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        ui.label(reg("Angle", 13.5).color(MUTED()));
        ui.spacing_mut().slider_width = (w - 100.0).clamp(50.0, 170.0);
        let mut a = st.doc.sel_angle();
        if ui.add(egui::Slider::new(&mut a, -180.0..=180.0).suffix("°").step_by(1.0)).changed() {
            st.doc.sel_set_angle(a);
        }
    });
    ui.horizontal(|ui| {
        if btn_small(ui, "Flip ↔", Kind::Ghost, true, sz).on_hover_text("Flip the selected pixels left to right").clicked() {
            st.doc.sel_flip(true);
        }
        if btn_small(ui, "Flip ↕", Kind::Ghost, true, sz).on_hover_text("Flip the selected pixels top to bottom").clicked() {
            st.doc.sel_flip(false);
        }
    });
    ui.horizontal(|ui| {
        if btn_small(ui, "Delete", Kind::Danger, true, sz).on_hover_text("Remove the selected pixels (Delete key)").clicked() {
            st.doc.sel_delete();
        }
        if btn_small(ui, "Done", Kind::Primary, true, sz).on_hover_text("Put the pixels down (Enter)").clicked() {
            st.doc.deselect();
            st.sel_drag = SelDrag::None;
        }
    });
    hint(ui, "Arrow keys nudge by one pixel. Hold Shift while turning to step by 15°.");
}

fn brush(ui: &mut Ui, st: &mut Studio, w: f32) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        ui.label(reg("Size", 13.5).color(MUTED()));
        ui.spacing_mut().slider_width = (w - 100.0).clamp(50.0, 170.0);
        ui.add(egui::Slider::new(&mut st.doc.brush, 1..=16));
    });
    hint(ui, "Press [ and ] to change the size.");
    ui.add_space(2.0);
    ui.checkbox(&mut st.doc.mirror_x, reg("Mirror left to right", 13.5));
    ui.checkbox(&mut st.doc.mirror_y, reg("Mirror top to bottom", 13.5));
    if st.tool == Tool::Rect {
        ui.checkbox(&mut st.filled, reg("Fill boxes in", 13.5));
    }
}

fn adjust(ui: &mut Ui, st: &mut Studio, out: &mut Out, w: f32) {
    ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
    let sz = vec2(((w - 8.0) / 2.0).floor(), 32.0);
    ui.horizontal(|ui| {
        if btn_small(ui, "Flip ↔", Kind::Ghost, true, sz).on_hover_text("Flip left to right").clicked() {
            st.doc.flip(true);
        }
        if btn_small(ui, "Flip ↕", Kind::Ghost, true, sz).on_hover_text("Flip top to bottom").clicked() {
            st.doc.flip(false);
        }
    });
    ui.horizontal(|ui| {
        let can = st.doc.can_rotate();
        if btn_small(ui, "Rotate", Kind::Ghost, can, sz).on_disabled_hover_text("Only square textures can be rotated").clicked() {
            st.doc.rotate();
        }
        if btn_small(ui, "Clear", Kind::Ghost, true, sz).on_hover_text("Make this frame see-through").clicked() {
            st.doc.clear_frame();
        }
    });
    ui.horizontal(|ui| {
        if btn_small(ui, "Lighter", Kind::Ghost, true, sz).clicked() {
            st.doc.shade(1.12);
        }
        if btn_small(ui, "Darker", Kind::Ghost, true, sz).clicked() {
            st.doc.shade(0.88);
        }
    });
    ui.horizontal(|ui| {
        let what = if st.doc.has_selection() { "the selection" } else { "the whole texture" };
        if btn_small(ui, "Copy", Kind::Ghost, true, sz).on_hover_text(format!("Copy {} (Ctrl+C)", what)).clicked() {
            let ctx = ui.ctx().clone();
            st.copy_pixels(&ctx, false);
        }
        if btn_small(ui, "Paste", Kind::Ghost, clip_has(), sz)
            .on_hover_text("Paste what you copied, even from another texture (Ctrl+V). Drag it into place, then press Enter.")
            .on_disabled_hover_text("Copy something first (Ctrl+C)")
            .clicked()
        {
            st.paste_pixels();
        }
    });
    ui.horizontal(|ui| {
        if btn_small(ui, "Picture…", Kind::Ghost, true, sz).on_hover_text("Replace the texture with a picture file").clicked() {
            out.pick_picture = true;
        }
        let changed = st.doc.changed;
        if btn_small(ui, "Revert", Kind::Ghost, changed, sz).on_hover_text("Go back to how it was when you opened it").clicked() {
            st.doc.start_over();
        }
    });
}

fn size_and_view(ui: &mut Ui, st: &mut Studio, w: f32) {
    label(ui, "Texture size");
    let mut pick: Option<usize> = None;
    egui::ComboBox::from_id_salt("pk-ed-size")
        .width((w - 4.0).max(80.0))
        .selected_text(reg(format!("{} × {} px", st.doc.w, st.doc.h), 14.0))
        .show_ui(ui, |ui| {
            for r in RESOLUTIONS {
                if ui.selectable_label(st.doc.w == r as usize, format!("{0} × {0} px", r)).clicked() {
                    pick = Some(r as usize);
                }
            }
        });
    if let Some(r) = pick {
        st.doc.resize(r);
    }
    hint(ui, "More pixels means more detail. Your art is scaled up for you.");
    ui.add_space(6.0);
    ui.checkbox(&mut st.grid, reg("Show pixel grid", 13.5));
}

/* ------------------------------------------------------------------ */
/* Animation timeline                                                   */
/* ------------------------------------------------------------------ */

fn timeline(ui: &mut Ui, st: &mut Studio) {
    card(Margin::symmetric(16.0, 10.0)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        if !st.doc.is_animated() {
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    ui.label(bold("Animation", 14.0));
                    hint(ui, "Make this texture move: add frames, paint each one, set the speed.");
                });
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if btn(ui, "Make animated", Kind::Primary, true, vec2(150.0, 38.0)).clicked() {
                        st.doc.add_frame();
                        st.playing = true;
                        st.onion = true;
                    }
                });
            });
            return;
        }
        ui.horizontal_top(|ui| {
            let left_w = (ui.available_width() - 150.0).max(240.0);
            ui.vertical(|ui| {
                ui.set_width(left_w);
                ui.label(bold(format!("Animation  ·  {} frames", st.doc.frames.len()), 14.0));
                let mut pick: Option<usize> = None;
                let mut del: Option<usize> = None;
                let mut dup: Option<usize> = None;
                egui::ScrollArea::horizontal().id_salt("pk-strip").auto_shrink([false, true]).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        for i in 0..st.doc.frames.len() {
                            let (r, resp) = ui.allocate_exact_size(vec2(56.0, 56.0), Sense::click());
                            checker(ui.painter(), r, 6.0);
                            if let Some(t) = st.tex(i) {
                                draw_fit(&ui.painter().with_clip_rect(r), t, r);
                            }
                            let on = i == st.doc.cur;
                            ui.painter().rect_stroke(r, 6.0, Stroke::new(if on { 2.5_f32 } else { 1.0_f32 }, if on { ACCENT() } else { LINE() }));
                            ui.painter().text(r.left_top() + vec2(6.0, 4.0), egui::Align2::LEFT_TOP, (i + 1).to_string(), font_bold(12.0), Color32::WHITE);
                            // a small x on the hovered frame deletes it
                            let xr = Rect::from_center_size(r.right_top() + vec2(-10.0, 10.0), vec2(20.0, 20.0));
                            let xresp = ui.interact(xr, ui.id().with(("pk-del", i)), Sense::click());
                            if resp.hovered() || xresp.hovered() {
                                ui.painter().circle_filled(xr.center(), 8.0, if xresp.hovered() { DANGER() } else { rgba(0x000000, 0.65) });
                                let xs = Stroke::new(1.6_f32, Color32::WHITE);
                                let d = 3.0;
                                ui.painter().line_segment([xr.center() + vec2(-d, -d), xr.center() + vec2(d, d)], xs);
                                ui.painter().line_segment([xr.center() + vec2(-d, d), xr.center() + vec2(d, -d)], xs);
                            }
                            if xresp.on_hover_text("Delete this frame").on_hover_cursor(CursorIcon::PointingHand).clicked() {
                                del = Some(i);
                            }
                            let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
                            if resp.clicked() {
                                pick = Some(i);
                            }
                            resp.context_menu(|ui| {
                                if ui.button("Copy frame").clicked() {
                                    dup = Some(i);
                                    ui.close_menu();
                                }
                                if ui.button("Delete frame").clicked() {
                                    del = Some(i);
                                    ui.close_menu();
                                }
                            });
                        }
                    });
                });
                if let Some(i) = pick {
                    st.doc.cur = i;
                }
                if let Some(i) = dup {
                    st.doc.cur = i;
                    st.doc.add_frame();
                }
                if let Some(i) = del {
                    st.doc.cur = i;
                    st.doc.delete_frame();
                }
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
                    if btn_small(ui, "Copy frame", Kind::Ghost, true, vec2(100.0, 30.0)).clicked() {
                        st.doc.add_frame();
                    }
                    if btn_small(ui, "Delete frame", Kind::Danger, true, vec2(100.0, 30.0)).on_hover_text("Delete the selected frame (Delete key). Delete down to one frame to stop animating.").clicked() {
                        st.doc.delete_frame();
                    }
                    if btn_small(ui, "Earlier", Kind::Ghost, st.doc.cur > 0, vec2(70.0, 30.0)).clicked() {
                        st.doc.move_frame(-1);
                    }
                    if btn_small(ui, "Later", Kind::Ghost, st.doc.cur + 1 < st.doc.frames.len(), vec2(70.0, 30.0)).clicked() {
                        st.doc.move_frame(1);
                    }
                });
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().slider_width = 130.0;
                    if ui.add(egui::Slider::new(&mut st.doc.frametime, 1..=40).text("ticks per frame")).changed() {
                        st.doc.changed = true;
                    }
                    ui.label(reg(format!("{:.1} frames a second", 20.0 / st.doc.frametime.max(1) as f32), 12.5).color(MUTED()));
                    if ui.checkbox(&mut st.doc.interpolate, reg("Blend frames", 13.5)).changed() {
                        st.doc.changed = true;
                    }
                    ui.checkbox(&mut st.onion, reg("Show previous frame", 13.5));
                });
                // this frame can last longer or shorter than the others
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().slider_width = 130.0;
                    let i = st.doc.cur.min(st.doc.times.len().saturating_sub(1));
                    let mut own = st.doc.times.get(i).copied().unwrap_or(0) > 0;
                    if ui.checkbox(&mut own, reg("This frame has its own speed", 13.5)).changed() {
                        st.doc.times[i] = if own { st.doc.frametime } else { 0 };
                        st.doc.changed = true;
                    }
                    if own {
                        let mut t = st.doc.times[i];
                        if ui.add(egui::Slider::new(&mut t, 1..=200).text("ticks")).changed() {
                            st.doc.times[i] = t;
                            st.doc.changed = true;
                        }
                    }
                });
            });
            ui.vertical(|ui| {
                ui.label(bold("Preview", 14.0));
                let (r, _) = ui.allocate_exact_size(vec2(96.0, 96.0), Sense::hover());
                checker(ui.painter(), r, 8.0);
                let (a, b, frac) = preview_pair(ui.ctx(), st);
                let p = ui.painter().with_clip_rect(r);
                if let Some(t) = st.tex(a) {
                    draw_fit(&p, t, r);
                }
                if st.doc.interpolate && a != b {
                    if let Some(t) = st.tex(b) {
                        draw_fit_tint(&p, t, r, Color32::from_white_alpha((frac * 255.0) as u8));
                    }
                }
                let play_label = if st.playing { "Pause" } else { "Play" };
                if btn_small(ui, play_label, Kind::Ghost, true, vec2(96.0, 30.0)).clicked() {
                    st.playing = !st.playing;
                }
                if btn_small(ui, "Full screen", Kind::Ghost, true, vec2(96.0, 30.0)).on_hover_text("Show the animation as big as the window").clicked() {
                    st.full_preview = true;
                }
            });
        });
    });
}

/// Which two frames the preview shows right now and how far it is from one to the next.
fn preview_pair(ctx: &egui::Context, st: &Studio) -> (usize, usize, f32) {
    if st.playing {
        ctx.request_repaint();
        // every frame lasts its own number of ticks
        st.doc.frame_at(ctx.input(|i| i.time))
    } else {
        (st.doc.cur, st.doc.cur, 0.0)
    }
}

/// The animation as large as the window allows, over everything else.
fn full_preview(ctx: &egui::Context, st: &mut Studio) {
    let screen = ctx.screen_rect();
    let (a, b, frac) = preview_pair(ctx, st);
    let mut close = false;
    let mut toggle_os = false;
    let os_now = ctx.input(|i| i.viewport().fullscreen).unwrap_or(false);
    egui::Area::new(egui::Id::new("pk-full-preview"))
        .order(egui::Order::Foreground)
        .fixed_pos(screen.min)
        .show(ctx, |ui| {
            ui.set_clip_rect(screen);
            let (full, resp) = ui.allocate_exact_size(screen.size(), Sense::click());
            let bar_h = 56.0;
            let pic = Rect::from_min_max(
                full.min + vec2(24.0, 24.0),
                pos2(full.max.x - 24.0, (full.max.y - bar_h - 12.0).max(full.min.y + 60.0)),
            );
            let p = ui.painter().clone();
            p.rect_filled(full, 0.0, FIELD_BG());
            if let Some(t) = st.tex(a) {
                let [tw, th] = t.size();
                let (fw, fh) = (tw as f32, th as f32);
                let side = pic.width().min(pic.height());
                let m = fw.max(fh).max(1.0);
                let sc = if side >= m { (side / m).floor() } else { side / m };
                let img = Rect::from_center_size(pic.center(), vec2(fw * sc, fh * sc));
                checker(&p, img, 16.0);
                let pc = p.with_clip_rect(pic);
                draw_fit(&pc, t, pic);
                if st.doc.interpolate && a != b {
                    if let Some(t2) = st.tex(b) {
                        draw_fit_tint(&pc, t2, pic, Color32::from_white_alpha((frac * 255.0) as u8));
                    }
                }
            }
            if resp.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                st.playing = !st.playing;
            }
            let bar = Rect::from_min_max(pos2(full.min.x, full.max.y - bar_h - 4.0), pos2(full.max.x, full.max.y - 4.0));
            let info = format!(
                "{} frames  ·  {:.1} a second  ·  click or press Space to {}  ·  Esc to close",
                st.doc.frames.len(),
                20.0 / st.doc.frametime.max(1) as f32,
                if st.playing { "pause" } else { "play" }
            );
            p.text(pos2(bar.center().x, bar.top() + 8.0), egui::Align2::CENTER_CENTER, info, font_reg(12.5), MUTED());
            let total = 96.0 + 150.0 + 96.0 + 16.0;
            let row = Rect::from_min_size(pos2(bar.center().x - total / 2.0, bar.top() + 20.0), vec2(total, 32.0));
            ui.allocate_new_ui(egui::UiBuilder::new().max_rect(row).layout(Layout::left_to_right(Align::Center)), |ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                let play_label = if st.playing { "Pause" } else { "Play" };
                if btn_small(ui, play_label, Kind::Ghost, true, vec2(96.0, 32.0)).clicked() {
                    st.playing = !st.playing;
                }
                let os_label = if os_now { "Leave full screen" } else { "Fill the screen" };
                if btn_small(ui, os_label, Kind::Ghost, true, vec2(150.0, 32.0)).on_hover_text("Also make the whole window full screen").clicked() {
                    toggle_os = true;
                }
                if btn_small(ui, "Close", Kind::Primary, true, vec2(96.0, 32.0)).clicked() {
                    close = true;
                }
            });
        });
    if toggle_os {
        ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(!os_now));
        st.os_full = !os_now;
    }
    if close {
        st.close_full(ctx);
    }
}

/// A dashed outline that crawls along its edge, black underneath so it shows on any colour.
fn ants(p: &egui::Painter, a: Pos2, b: Pos2, phase: f32) {
    p.line_segment([a, b], Stroke::new(1.5_f32, Color32::BLACK));
    let d = b - a;
    let len = d.length();
    if len < 1.0 {
        return;
    }
    let dir = d / len;
    let dash = 5.0;
    let mut t = -(phase % (dash * 2.0));
    while t < len {
        let (s0, e0) = (t.max(0.0), (t + dash).min(len));
        if e0 > s0 {
            p.line_segment([a + dir * s0, a + dir * e0], Stroke::new(1.5_f32, Color32::WHITE));
        }
        t += dash * 2.0;
    }
}

/* ------------------------------------------------------------------ */
/* Canvas                                                               */
/* ------------------------------------------------------------------ */

fn canvas(ui: &mut Ui, st: &mut Studio) {
    let footer_h = 44.0;
    ui.spacing_mut().item_spacing.y = 8.0;
    let avail = ui.available_size();
    let size = vec2(avail.x, (avail.y - footer_h).max(100.0));
    let (area, resp) = ui.allocate_exact_size(size, Sense::click_and_drag());
    let painter = ui.painter_at(area);
    painter.rect_filled(area, 16.0, FIELD_BG());

    // a selection only lives while the Select tool is in use, and on its own frame
    let stale = st.doc.sel_frame().map_or(false, |f| f != st.doc.cur);
    if stale || !matches!(st.tool, Tool::Select | Tool::Hand) {
        st.doc.deselect();
        st.sel_drag = SelDrag::None;
    }

    let (dw, dh) = (st.doc.w as f32, st.doc.h as f32);
    if st.fit {
        st.zoom = ((area.width() - 48.0) / dw).min((area.height() - 48.0) / dh).floor().clamp(1.0, 64.0);
        st.pan = Vec2::ZERO;
    }

    // the wheel zooms around the pointer
    let hover = resp.hover_pos();
    if let Some(hp) = hover {
        st.scroll += ui.input(|i| i.raw_scroll_delta.y);
        if st.scroll.abs() >= 20.0 {
            let up = st.scroll > 0.0;
            st.scroll = 0.0;
            st.zoom_by(up, hp, area.center());
        }
    } else {
        st.scroll = 0.0;
    }

    // middle mouse, the Move tool or Space move the view
    let space = ui.input(|i| i.key_down(Key::Space));
    let hand = st.tool == Tool::Hand || space;
    let panning = resp.dragged_by(PointerButton::Middle) || (hand && resp.dragged_by(PointerButton::Primary));
    if panning {
        st.pan += resp.drag_delta();
        st.fit = false;
    }
    let lim = vec2(
        (area.width() / 2.0 + dw * st.zoom / 2.0 - 40.0).max(0.0),
        (area.height() / 2.0 + dh * st.zoom / 2.0 - 40.0).max(0.0),
    );
    st.pan = vec2(st.pan.x.clamp(-lim.x, lim.x), st.pan.y.clamp(-lim.y, lim.y));

    let z = st.zoom;
    let img = Rect::from_center_size(area.center() + st.pan, vec2(dw * z, dh * z));
    let to_px = |p: Pos2| -> (i32, i32) { (((p.x - img.left()) / z).floor() as i32, ((p.y - img.top()) / z).floor() as i32) };
    let to_screen = |x: f32, y: f32| -> Pos2 { pos2(img.left() + x * z, img.top() + y * z) };
    let handle_of = |g: &SelGeom| -> Pos2 {
        let up = g.up();
        to_screen(g.cx + up.0 * g.hh, g.cy + up.1 * g.hh) + vec2(up.0, up.1) * HANDLE_GAP
    };
    let cell = |x0: i32, y0: i32, x1: i32, y1: i32| -> Rect {
        Rect::from_min_max(
            pos2(img.left() + x0 as f32 * z, img.top() + y0 as f32 * z),
            pos2(img.left() + (x1 + 1) as f32 * z, img.top() + (y1 + 1) as f32 * z),
        )
    };

    /* ---- painting ---- */
    let (pressed, down) = ui.input(|i| (i.pointer.primary_pressed(), i.pointer.primary_down()));
    let pointer = ui.input(|i| i.pointer.interact_pos());
    if !hand && !panning {
        if pressed {
            if let Some(p) = hover.map(|p| to_px(p)) {
                let c = st.color;
                match st.tool {
                    Tool::Fill => {
                        if st.doc.inside(p.0, p.1) {
                            st.remember();
                            st.doc.snapshot();
                            st.doc.flood(p.0, p.1, c);
                        }
                    }
                    Tool::Pencil | Tool::Eraser => {
                        if st.tool == Tool::Pencil {
                            st.remember();
                        }
                        let paint = if st.tool == Tool::Eraser { CLEAR } else { c };
                        st.doc.snapshot();
                        st.doc.stroke(None, p, paint);
                        st.stroking = true;
                        st.last = Some(p);
                    }
                    Tool::Line | Tool::Rect => {
                        st.remember();
                        st.shape = Some((p, p));
                    }
                    Tool::Select => {
                        if let Some(hp) = hover {
                            let (fx, fy) = ((hp.x - img.left()) / z, (hp.y - img.top()) / z);
                            match st.doc.sel_geom() {
                                Some(g) if handle_of(&g).distance(hp) <= 11.0 => {
                                    let mid = to_screen(g.cx, g.cy);
                                    let ang = (hp.y - mid.y).atan2(hp.x - mid.x).to_degrees() + 90.0;
                                    st.sel_drag = SelDrag::Turn(g.angle - ang);
                                }
                                Some(g) if g.contains(fx, fy) => st.sel_drag = SelDrag::Move(p),
                                _ => {
                                    st.doc.deselect();
                                    st.sel_drag = SelDrag::Marquee(p, p);
                                }
                            }
                        }
                    }
                    Tool::Picker | Tool::Hand => {}
                }
            }
        }
        if down {
            if let Some(p) = pointer.map(|p| to_px(p)) {
                match st.tool {
                    Tool::Pencil | Tool::Eraser if st.stroking => {
                        if st.last != Some(p) {
                            let paint = if st.tool == Tool::Eraser { CLEAR } else { st.color };
                            st.doc.stroke(st.last, p, paint);
                            st.last = Some(p);
                        }
                    }
                    Tool::Line | Tool::Rect => {
                        if let Some((a, _)) = st.shape {
                            st.shape = Some((a, p));
                        }
                    }
                    Tool::Picker => {
                        if resp.hovered() && st.doc.inside(p.0, p.1) {
                            st.pick_from(p.0, p.1);
                        }
                    }
                    Tool::Select => {
                        let drag = st.sel_drag;
                        match drag {
                            SelDrag::Marquee(a, _) => st.sel_drag = SelDrag::Marquee(a, p),
                            SelDrag::Move(last) => {
                                if last != p {
                                    st.doc.sel_move(p.0 - last.0, p.1 - last.1);
                                    st.sel_drag = SelDrag::Move(p);
                                }
                            }
                            SelDrag::Turn(off) => {
                                if let (Some(g), Some(pp)) = (st.doc.sel_geom(), pointer) {
                                    let mid = to_screen(g.cx, g.cy);
                                    let mut a = (pp.y - mid.y).atan2(pp.x - mid.x).to_degrees() + 90.0 + off;
                                    if ui.input(|i| i.modifiers.shift) {
                                        a = (a / 15.0).round() * 15.0;
                                    } else {
                                        // a light pull towards straight and quarter turns
                                        let q = (a / 90.0).round() * 90.0;
                                        if (a - q).abs() < 3.0 {
                                            a = q;
                                        }
                                    }
                                    st.doc.sel_set_angle(a);
                                }
                            }
                            SelDrag::None => {}
                        }
                    }
                    _ => {}
                }
            }
        }
        if resp.secondary_clicked() {
            if let Some(p) = hover.map(|p| to_px(p)) {
                if st.doc.inside(p.0, p.1) {
                    st.pick_from(p.0, p.1);
                }
            }
        }
    }
    if !down || hand || panning {
        if let SelDrag::Marquee(a, b) = st.sel_drag {
            if a != b {
                st.doc.select_rect(a, b);
            } else {
                st.doc.deselect();
            }
        }
        st.sel_drag = SelDrag::None;
        st.stroking = false;
        st.last = None;
        if let Some((a, b)) = st.shape.take() {
            if !hand && !panning {
                let c = st.color;
                let pts = shape_points(st.tool, a, b, st.filled);
                st.doc.snapshot();
                st.doc.stamp_all(&pts, c);
            }
        }
    }

    /* ---- drawing ---- */
    st.sync_tex(ui.ctx());
    checker(&painter, img, 12.0);
    if let Some(t) = st.tex(st.doc.cur) {
        painter.image(t.id(), img, uv_full(), Color32::WHITE);
    }
    if st.onion && st.doc.is_animated() {
        let prev = (st.doc.cur + st.doc.frames.len() - 1) % st.doc.frames.len();
        if let Some(t) = st.tex(prev) {
            painter.image(t.id(), img, uv_full(), Color32::from_white_alpha(80));
        }
    }
    let vis = img.intersect(area);
    if st.grid && z >= 6.0 && vis.width() > 0.0 && vis.height() > 0.0 {
        let minor = Stroke::new(1.0_f32, rgba(0x000000, 0.26));
        let major = Stroke::new(1.0_f32, rgba(0x000000, 0.55));
        let x0 = ((vis.left() - img.left()) / z).floor().max(1.0) as usize;
        let x1 = (((vis.right() - img.left()) / z).ceil() as usize).min(st.doc.w);
        let y0 = ((vis.top() - img.top()) / z).floor().max(1.0) as usize;
        let y1 = (((vis.bottom() - img.top()) / z).ceil() as usize).min(st.doc.h);
        for x in x0..x1 {
            let px = img.left() + x as f32 * z;
            let s = if st.doc.w > 16 && x % 16 == 0 { major } else { minor };
            painter.line_segment([pos2(px, vis.top()), pos2(px, vis.bottom())], s);
        }
        for y in y0..y1 {
            let py = img.top() + y as f32 * z;
            let s = if st.doc.h > 16 && y % 16 == 0 { major } else { minor };
            painter.line_segment([pos2(vis.left(), py), pos2(vis.right(), py)], s);
        }
    }
    let guide = Stroke::new(1.5_f32, alpha(VIOLET(), 0.8));
    if st.doc.mirror_x {
        painter.line_segment([pos2(img.center().x, img.top()), pos2(img.center().x, img.bottom())], guide);
    }
    if st.doc.mirror_y {
        painter.line_segment([pos2(img.left(), img.center().y), pos2(img.right(), img.center().y)], guide);
    }
    if let Some(g) = st.doc.sel_geom() {
        let t = ui.input(|i| i.time) as f32;
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(60));
        let c: Vec<Pos2> = g.corners().iter().map(|&(x, y)| to_screen(x, y)).collect();
        for i in 0..4 {
            ants(&painter, c[i], c[(i + 1) % 4], t * 14.0);
        }
        // the turn handle: a round knob on a short stalk above the top edge
        let up = g.up();
        let top = to_screen(g.cx + up.0 * g.hh, g.cy + up.1 * g.hh);
        let knob = handle_of(&g);
        painter.line_segment([top, knob], Stroke::new(1.5_f32, Color32::WHITE));
        let active = matches!(st.sel_drag, SelDrag::Turn(_));
        painter.circle_filled(knob, 7.0, if active { ACCENT() } else { VIOLET() });
        painter.circle_stroke(knob, 7.0, Stroke::new(1.5_f32, Color32::WHITE));
    }
    if let SelDrag::Marquee(a, b) = st.sel_drag {
        let r = cell(a.0.min(b.0), a.1.min(b.1), a.0.max(b.0), a.1.max(b.1));
        painter.rect_filled(r, 0.0, alpha(VIOLET(), 0.18));
        painter.rect_stroke(r, 0.0, Stroke::new(1.5_f32, Color32::WHITE));
    }
    if let Some((a, b)) = st.shape {
        let [r, g, bl, _] = st.color;
        let col = Color32::from_rgba_unmultiplied(r, g, bl, 170);
        for (x, y) in shape_points(st.tool, a, b, st.filled) {
            let (x0, y0, x1, y1) = st.doc.brush_box(x, y);
            painter.rect_filled(cell(x0, y0, x1, y1), 0.0, col);
        }
    }
    let hov_px = hover.map(|p| to_px(p)).filter(|&(x, y)| st.doc.inside(x, y));
    if !hand && !panning {
        if let Some((x, y)) = hov_px {
            let single = matches!(st.tool, Tool::Fill | Tool::Picker | Tool::Select);
            let (x0, y0, x1, y1) = if single { (x, y, x, y) } else { st.doc.brush_box(x, y) };
            let r = cell(x0, y0, x1, y1);
            if st.tool != Tool::Eraser && !single {
                let [cr, cg, cb, _] = st.color;
                painter.rect_filled(r, 0.0, Color32::from_rgba_unmultiplied(cr, cg, cb, 90));
            }
            painter.rect_stroke(r, 0.0, Stroke::new(1.5_f32, Color32::WHITE));
        }
    }
    ui.painter().rect_stroke(area, 16.0, Stroke::new(1.0_f32, LINE()));
    if resp.hovered() {
        let sel_icon = if st.tool == Tool::Select && !hand {
            let g = st.doc.sel_geom();
            match (g, hover) {
                (Some(g), Some(hp)) => {
                    let (fx, fy) = ((hp.x - img.left()) / z, (hp.y - img.top()) / z);
                    if matches!(st.sel_drag, SelDrag::Turn(_)) {
                        Some(CursorIcon::Grabbing)
                    } else if handle_of(&g).distance(hp) <= 11.0 {
                        Some(CursorIcon::Grab)
                    } else if matches!(st.sel_drag, SelDrag::Move(_)) || g.contains(fx, fy) {
                        Some(CursorIcon::Move)
                    } else {
                        None
                    }
                }
                _ => None,
            }
        } else {
            None
        };
        let icon = if panning {
            CursorIcon::Grabbing
        } else if hand {
            CursorIcon::Grab
        } else if let Some(i) = sel_icon {
            i
        } else {
            CursorIcon::Crosshair
        };
        ui.ctx().set_cursor_icon(icon);
    }

    /* ---- footer: where the pointer is, and zoom ---- */
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        match hov_px {
            Some((x, y)) => {
                let c = st.doc.px(x, y);
                let (sw, _) = ui.allocate_exact_size(vec2(16.0, 16.0), Sense::hover());
                checker(ui.painter(), sw, 4.0);
                ui.painter().rect_filled(sw, 3.0, px_color(c));
                ui.painter().rect_stroke(sw, 3.0, Stroke::new(1.0_f32, LINE()));
                ui.label(reg(format!("{}, {}   #{:02X}{:02X}{:02X}", x + 1, y + 1, c[0], c[1], c[2]), 12.5).color(MUTED()));
            }
            None => {
                let t = if st.fit { "Scroll to zoom, hold Space to move" } else { "Scroll to zoom, hold Space or middle-drag to move" };
                ui.label(reg(t, 12.5).color(MUTED()));
            }
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let centre = area.center();
            if btn_small(ui, "+", Kind::Ghost, st.zoom < 64.0, vec2(34.0, 30.0)).clicked() {
                let anchor = centre + st.pan;
                st.zoom_by(true, anchor, centre);
            }
            ui.label(reg(format!("{}×", st.zoom), 13.0).color(MUTED()));
            if btn_small(ui, "−", Kind::Ghost, st.zoom > 1.0, vec2(34.0, 30.0)).clicked() {
                let anchor = centre + st.pan;
                st.zoom_by(false, anchor, centre);
            }
            if btn_small(ui, "Fit", Kind::Ghost, !st.fit, vec2(48.0, 30.0)).clicked() {
                st.fit = true;
            }
            if btn_small(ui, if st.grid { "Grid on" } else { "Grid off" }, Kind::Ghost, true, vec2(76.0, 30.0)).clicked() {
                st.grid = !st.grid;
            }
        });
    });
}
