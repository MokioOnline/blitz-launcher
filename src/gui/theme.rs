//! Colours, fonts and the dark Blitz look.

use std::cell::{Cell, RefCell};

use eframe::egui::epaint::{Mesh, Vertex, WHITE_UV};
use eframe::egui::{self, Color32, FontData, FontDefinitions, FontFamily, FontId, Rect, RichText, Rounding, Stroke};

use super::fonts;
use crate::appearance::{Rgb, Source, Theme};

pub const fn rgb(h: u32) -> Color32 {
    Color32::from_rgb((h >> 16) as u8, (h >> 8) as u8, h as u8)
}

pub fn rgba(h: u32, a: f32) -> Color32 {
    Color32::from_rgba_unmultiplied((h >> 16) as u8, (h >> 8) as u8, h as u8, (a * 255.0) as u8)
}

/// Every colour the app is drawn with right now. Changing the theme swaps this.
#[derive(Clone, Copy)]
pub struct Palette {
    bg: Color32,
    sidebar: Color32,
    panel: Color32,
    panel2: Color32,
    line: Color32,
    dialog_line: Color32,
    field_bg: Color32,
    text: Color32,
    muted: Color32,
    on_primary: Color32,
    primary: Color32,
    accent: Color32,
    blue: Color32,
    red: Color32,
    green: Color32,
    amber: Color32,
    danger: Color32,
    overlay: Color32,
}

impl Palette {
    const BLITZ: Palette = Palette {
        bg: rgb(0x0a0916),
        sidebar: rgb(0x0e0d20),
        panel: rgb(0x121127),
        panel2: rgb(0x1a1936),
        line: rgb(0x2a2852),
        dialog_line: rgb(0x3a3680),
        field_bg: rgb(0x060510),
        text: rgb(0xefeeff),
        muted: rgb(0x9a97c4),
        on_primary: rgb(0xffffff),
        primary: rgb(0x8b5cf6),
        accent: rgb(0xb79cff),
        blue: rgb(0x4f7cff),
        red: rgb(0xff3b5c),
        green: rgb(0x59e0a0),
        amber: rgb(0xffc857),
        danger: rgb(0xff5470),
        overlay: rgb(0xffffff),
    };

    fn of(t: &Theme) -> Palette {
        let c = &t.colors;
        let k = |r: Rgb| Color32::from_rgb(r.0[0], r.0[1], r.0[2]);
        Palette {
            bg: k(c.background),
            sidebar: k(c.sidebar),
            panel: k(c.panel),
            panel2: k(c.panel_alt),
            line: k(c.border),
            dialog_line: k(c.dialog_border),
            field_bg: k(c.input),
            text: k(c.text),
            muted: k(c.muted),
            on_primary: k(c.on_primary),
            primary: k(c.primary),
            accent: k(c.accent),
            blue: k(c.blue),
            red: k(c.red),
            green: k(c.green),
            amber: k(c.amber),
            danger: k(c.danger),
            overlay: k(c.overlay),
        }
    }
}

#[derive(Default)]
struct Grads {
    bg: Option<Vec<Source>>,
    side: Option<Vec<Source>>,
}

thread_local! {
    static PAL: Cell<Palette> = const { Cell::new(Palette::BLITZ) };
    static GRADS: RefCell<Grads> = RefCell::new(Grads::default());
}

macro_rules! slots {
    ($($name:ident => $field:ident),* $(,)?) => {
        $(
            #[allow(non_snake_case)]
            pub fn $name() -> Color32 {
                PAL.with(|p| p.get().$field)
            }
        )*
    };
}

slots! {
    BG => bg,
    SIDEBAR => sidebar,
    PANEL => panel,
    PANEL2 => panel2,
    LINE => line,
    DIALOG_LINE => dialog_line,
    FIELD_BG => field_bg,
    TEXT => text,
    MUTED => muted,
    ON_PRIMARY => on_primary,
    VIOLET => primary,
    ACCENT => accent,
    BLUE => blue,
    RED => red,
    GREEN => green,
    AMBER => amber,
    DANGER => danger,
    OVERLAY => overlay,
}

pub fn alpha(c: Color32, a: f32) -> Color32 {
    Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), (a.clamp(0.0, 1.0) * 255.0) as u8)
}

/// The hover tint: white over dark themes, black over light ones.
pub fn overlay(a: f32) -> Color32 {
    alpha(OVERLAY(), a)
}

/// The border of something the pointer is over.
pub fn line_hot() -> Color32 {
    lerp(LINE(), ACCENT(), 0.35)
}

/// Text a little softer than the main text colour.
pub fn soft_text() -> Color32 {
    lerp(TEXT(), MUTED(), 0.3)
}

/// A gentler version of the danger colour, for error text.
pub fn danger_soft() -> Color32 {
    lerp(DANGER(), TEXT(), 0.3)
}

/// The edge of a button in the main colour.
pub fn primary_edge() -> Color32 {
    lerp(VIOLET(), TEXT(), 0.3)
}

pub fn hover_fill() -> Color32 {
    lerp(PANEL2(), ACCENT(), 0.12)
}

pub fn active_fill() -> Color32 {
    lerp(PANEL2(), ACCENT(), 0.22)
}

/// What a page or panel that sits on the background is filled with (nothing when a gradient is behind it).
pub fn page_fill() -> Color32 {
    if GRADS.with(|g| g.borrow().bg.is_some()) {
        Color32::TRANSPARENT
    } else {
        BG()
    }
}

pub fn side_fill() -> Color32 {
    if GRADS.with(|g| g.borrow().side.is_some()) {
        Color32::TRANSPARENT
    } else {
        SIDEBAR()
    }
}

/* ------------------------------------------------------------------ */
/* Gradients                                                           */
/* ------------------------------------------------------------------ */

fn weight(s: &Source, px: f32, py: f32) -> f32 {
    let a = s.angle.to_radians();
    let (dx, dy) = (a.sin(), -a.cos());
    let ext = dx.abs() + dy.abs();
    let t = ((px * dx + py * dy) / ext).clamp(-1.0, 1.0);
    ((t + 1.0) * 0.5).powf(s.strength.max(0.05))
}

/// The colour at `(px, py)`, both from -1 (top/left) to 1 (bottom/right): every colour is strongest
/// on the side it comes from and fades towards the opposite side. A lone colour fades into `base`.
pub fn gradient_color(sources: &[Source], base: Color32, px: f32, py: f32) -> Color32 {
    let mut sum = [0.0f32; 3];
    let mut wsum = 0.0f32;
    let mut add = |c: [u8; 3], w: f32| {
        for k in 0..3 {
            sum[k] += c[k] as f32 * w;
        }
        wsum += w;
    };
    for s in sources {
        add(s.color.0, weight(s, px, py));
    }
    if sources.len() == 1 {
        let s = &sources[0];
        let opp = Source { color: s.color, angle: s.angle + 180.0, strength: s.strength };
        add([base.r(), base.g(), base.b()], weight(&opp, px, py));
    }
    if wsum < 1e-4 {
        return base;
    }
    Color32::from_rgb((sum[0] / wsum) as u8, (sum[1] / wsum) as u8, (sum[2] / wsum) as u8)
}

/// Fill `rect` with a gradient (a grid of smoothly blended squares).
pub fn paint_gradient(p: &egui::Painter, rect: Rect, sources: &[Source], base: Color32) {
    if sources.is_empty() || rect.width() < 1.0 || rect.height() < 1.0 {
        return;
    }
    let nx = ((rect.width() / 48.0).ceil() as usize).clamp(2, 40);
    let ny = ((rect.height() / 48.0).ceil() as usize).clamp(2, 28);
    let mut mesh = Mesh::default();
    for j in 0..=ny {
        for i in 0..=nx {
            let (u, v) = (i as f32 / nx as f32, j as f32 / ny as f32);
            let pos = egui::pos2(rect.left() + rect.width() * u, rect.top() + rect.height() * v);
            mesh.vertices.push(Vertex { pos, uv: WHITE_UV, color: gradient_color(sources, base, u * 2.0 - 1.0, v * 2.0 - 1.0) });
        }
    }
    let row = (nx + 1) as u32;
    for j in 0..ny as u32 {
        for i in 0..nx as u32 {
            let a = j * row + i;
            mesh.indices.extend_from_slice(&[a, a + 1, a + row, a + 1, a + row + 1, a + row]);
        }
    }
    p.add(egui::Shape::mesh(mesh));
}

/// Paint the gradient background (if the theme has one) behind all panels.
pub fn paint_backdrop(ctx: &egui::Context) {
    GRADS.with(|g| {
        if let Some(src) = &g.borrow().bg {
            let p = ctx.layer_painter(egui::LayerId::background());
            paint_gradient(&p, ctx.screen_rect(), src, BG());
        }
    });
}

/// Paint the sidebar's gradient (if it has one) into `rect`.
pub fn paint_side_backdrop(ctx: &egui::Context, rect: Rect) {
    GRADS.with(|g| {
        if let Some(src) = &g.borrow().side {
            let p = ctx.layer_painter(egui::LayerId::background());
            paint_gradient(&p, rect, src, SIDEBAR());
        }
    });
}

pub fn lerp(a: Color32, b: Color32, t: f32) -> Color32 {
    let l = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t) as u8;
    Color32::from_rgb(l(a.r(), b.r()), l(a.g(), b.g()), l(a.b(), b.b()))
}

pub fn fam_bold() -> FontFamily {
    FontFamily::Name("bold".into())
}
pub fn fam_med() -> FontFamily {
    FontFamily::Name("medium".into())
}

pub fn reg(s: impl Into<String>, size: f32) -> RichText {
    RichText::new(s).size(size)
}
pub fn med(s: impl Into<String>, size: f32) -> RichText {
    RichText::new(s).size(size).family(fam_med())
}
pub fn bold(s: impl Into<String>, size: f32) -> RichText {
    RichText::new(s).size(size).family(fam_bold())
}
pub fn mono(s: impl Into<String>, size: f32) -> RichText {
    RichText::new(s).size(size).family(FontFamily::Monospace)
}

pub fn font_bold(size: f32) -> FontId {
    FontId::new(size, fam_bold())
}
pub fn font_med(size: f32) -> FontId {
    FontId::new(size, fam_med())
}
pub fn font_reg(size: f32) -> FontId {
    FontId::new(size, FontFamily::Proportional)
}

/// Load the fonts: the default plus every optional one, with `font_id` as the typeface in use.
pub fn apply_font(ctx: &egui::Context, font_id: &str) {
    let mut fonts = FontDefinitions::default();
    let fallback = fonts.families.get(&FontFamily::Proportional).cloned().unwrap_or_default();
    let data = |b: &'static [u8]| FontData::from_static(b);
    fonts.font_data.insert("poppins".to_owned(), data(include_bytes!("../../assets/fonts/poppins-Regular.ttf")));
    fonts.font_data.insert("poppins-medium".to_owned(), data(include_bytes!("../../assets/fonts/poppins-Medium.ttf")));
    fonts.font_data.insert("poppins-bold".to_owned(), data(include_bytes!("../../assets/fonts/poppins-Bold.ttf")));
    fonts.font_data.insert("blitz-mono".to_owned(), data(include_bytes!("../../assets/fonts/mono.ttf")));
    for c in fonts::all() {
        fonts.font_data.insert(format!("x-{}-r", c.id), data(c.regular));
        fonts.font_data.insert(format!("x-{}-b", c.id), data(c.bold));
        let mut list = vec![format!("x-{}-r", c.id)];
        list.extend(fallback.iter().cloned());
        fonts.families.insert(fonts::preview_family(c.id), list);
    }
    let (r, m, b) = match fonts::find(font_id) {
        Some(c) => (format!("x-{}-r", c.id), format!("x-{}-r", c.id), format!("x-{}-b", c.id)),
        None => ("poppins".to_owned(), "poppins-medium".to_owned(), "poppins-bold".to_owned()),
    };
    let with_fallback = |first: String| {
        let mut v = vec![first];
        v.extend(fallback.iter().cloned());
        v
    };
    fonts.families.insert(fonts::preview_family(fonts::DEFAULT_ID), with_fallback("poppins-bold".to_owned()));
    fonts.families.insert(FontFamily::Proportional, with_fallback(r));
    fonts.families.insert(fam_med(), with_fallback(m));
    fonts.families.insert(fam_bold(), with_fallback(b));
    fonts.families.entry(FontFamily::Monospace).or_default().insert(0, "blitz-mono".to_owned());
    ctx.set_fonts(fonts);
}

/// Use `theme` for everything drawn from now on.
pub fn apply_theme(ctx: &egui::Context, theme: &Theme) {
    PAL.with(|p| p.set(Palette::of(theme)));
    GRADS.with(|g| {
        let mut g = g.borrow_mut();
        g.bg = theme.background_gradient.clone();
        g.side = theme.sidebar_gradient.clone();
    });

    let mut v = if theme.is_light() { egui::Visuals::light() } else { egui::Visuals::dark() };
    v.panel_fill = page_fill();
    v.window_fill = PANEL();
    v.extreme_bg_color = FIELD_BG();
    v.faint_bg_color = overlay(0.03);
    v.window_stroke = Stroke::new(1.0_f32, DIALOG_LINE());
    v.window_rounding = Rounding::same(22.0);
    v.selection.bg_fill = alpha(VIOLET(), 0.45);
    v.selection.stroke = Stroke::new(1.0_f32, TEXT());
    v.hyperlink_color = ACCENT();
    v.widgets.noninteractive.bg_fill = PANEL();
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, LINE());
    v.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, TEXT());
    v.widgets.inactive.bg_fill = PANEL2();
    v.widgets.inactive.weak_bg_fill = overlay(0.05);
    v.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, LINE());
    v.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, TEXT());
    v.widgets.hovered.bg_fill = hover_fill();
    v.widgets.hovered.weak_bg_fill = overlay(0.09);
    v.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, line_hot());
    v.widgets.hovered.fg_stroke = Stroke::new(1.5_f32, TEXT());
    v.widgets.active.bg_fill = active_fill();
    v.widgets.active.weak_bg_fill = overlay(0.12);
    v.widgets.active.bg_stroke = Stroke::new(1.0_f32, VIOLET());
    v.widgets.active.fg_stroke = Stroke::new(2.0_f32, TEXT());
    v.widgets.open.bg_fill = PANEL2();
    v.widgets.open.weak_bg_fill = PANEL2();
    for w in [
        &mut v.widgets.noninteractive,
        &mut v.widgets.inactive,
        &mut v.widgets.hovered,
        &mut v.widgets.active,
        &mut v.widgets.open,
    ] {
        w.rounding = Rounding::same(10.0);
    }
    ctx.set_visuals(v);

    let mut style = (*ctx.style()).clone();
    style.spacing.item_spacing = egui::vec2(10.0, 10.0);
    style.spacing.button_padding = egui::vec2(14.0, 8.0);
    style.spacing.interact_size.y = 30.0;
    style.spacing.scroll.bar_width = 8.0;
    ctx.set_style(style);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn src(c: u32, angle: f32) -> Source {
        Source { color: Rgb::hex(c), angle, strength: 1.0 }
    }

    #[test]
    fn each_colour_is_strongest_on_the_side_its_angle_points_to() {
        let s = [src(0xff0000, 0.0), src(0x0000ff, 180.0)]; // red from the top, blue from the bottom
        let top = gradient_color(&s, Color32::BLACK, 0.0, -1.0);
        let bottom = gradient_color(&s, Color32::BLACK, 0.0, 1.0);
        let mid = gradient_color(&s, Color32::BLACK, 0.0, 0.0);
        assert!(top.r() > 250 && top.b() < 5, "{:?}", top);
        assert!(bottom.b() > 250 && bottom.r() < 5, "{:?}", bottom);
        assert!((mid.r() as i32 - mid.b() as i32).abs() <= 2 && mid.r() > 100, "{:?}", mid);
        // 90 degrees comes from the right-hand side
        let s = [src(0x00ff00, 90.0), src(0x000000, 270.0)];
        assert!(gradient_color(&s, Color32::BLACK, 1.0, 0.0).g() > 250);
        assert!(gradient_color(&s, Color32::BLACK, -1.0, 0.0).g() < 5);
    }

    #[test]
    fn a_single_colour_fades_into_the_base_colour() {
        let s = [src(0xffffff, 0.0)];
        let base = Color32::from_rgb(10, 20, 30);
        assert!(gradient_color(&s, base, 0.0, -1.0).r() > 250);
        let low = gradient_color(&s, base, 0.0, 1.0);
        assert!(low.r() < 12 && low.g() < 22, "{:?}", low);
        assert_eq!(gradient_color(&[], base, 0.0, 0.0), base);
    }
}
