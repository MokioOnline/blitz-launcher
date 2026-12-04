//! Colours, fonts and the dark Blitz look.

use eframe::egui::{self, Color32, FontData, FontDefinitions, FontFamily, FontId, RichText, Rounding, Stroke};

pub const fn rgb(h: u32) -> Color32 {
    Color32::from_rgb((h >> 16) as u8, (h >> 8) as u8, h as u8)
}

pub fn rgba(h: u32, a: f32) -> Color32 {
    Color32::from_rgba_unmultiplied((h >> 16) as u8, (h >> 8) as u8, h as u8, (a * 255.0) as u8)
}

pub const BG: Color32 = rgb(0x0a0916);
pub const PANEL: Color32 = rgb(0x121127);
pub const PANEL2: Color32 = rgb(0x1a1936);
pub const LINE: Color32 = rgb(0x2a2852);
pub const TEXT: Color32 = rgb(0xefeeff);
pub const MUTED: Color32 = rgb(0x9a97c4);
pub const ACCENT: Color32 = rgb(0xb79cff);
pub const DANGER: Color32 = rgb(0xff5470);
pub const RED: Color32 = rgb(0xff3b5c);
pub const VIOLET: Color32 = rgb(0x8b5cf6);
pub const BLUE: Color32 = rgb(0x4f7cff);
pub const GREEN: Color32 = rgb(0x59e0a0);
pub const AMBER: Color32 = rgb(0xffc857);
pub const DIALOG_LINE: Color32 = rgb(0x3a3680);
pub const FIELD_BG: Color32 = rgb(0x060510);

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

pub fn setup(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    fonts.font_data.insert(
        "poppins".to_owned(),
        FontData::from_static(include_bytes!("../../assets/fonts/poppins-Regular.ttf")),
    );
    fonts.font_data.insert(
        "poppins-medium".to_owned(),
        FontData::from_static(include_bytes!("../../assets/fonts/poppins-Medium.ttf")),
    );
    fonts.font_data.insert(
        "poppins-bold".to_owned(),
        FontData::from_static(include_bytes!("../../assets/fonts/poppins-Bold.ttf")),
    );
    fonts.font_data.insert("blitz-mono".to_owned(), FontData::from_static(include_bytes!("../../assets/fonts/mono.ttf")));

    fonts.families.entry(FontFamily::Proportional).or_default().insert(0, "poppins".to_owned());
    fonts.families.entry(FontFamily::Monospace).or_default().insert(0, "blitz-mono".to_owned());
    let prop = fonts.families.get(&FontFamily::Proportional).cloned().unwrap_or_default();
    let mut med_list = vec!["poppins-medium".to_owned()];
    med_list.extend(prop.iter().cloned());
    let mut bold_list = vec!["poppins-bold".to_owned()];
    bold_list.extend(prop.iter().cloned());
    fonts.families.insert(fam_med(), med_list);
    fonts.families.insert(fam_bold(), bold_list);
    ctx.set_fonts(fonts);

    let mut v = egui::Visuals::dark();
    v.panel_fill = BG;
    v.window_fill = PANEL;
    v.extreme_bg_color = FIELD_BG;
    v.faint_bg_color = rgba(0xffffff, 0.03);
    v.window_stroke = Stroke::new(1.0_f32, DIALOG_LINE);
    v.window_rounding = Rounding::same(22.0);
    v.selection.bg_fill = rgba(0x8b5cf6, 0.45);
    v.selection.stroke = Stroke::new(1.0_f32, TEXT);
    v.hyperlink_color = ACCENT;
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, LINE);
    v.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, TEXT);
    v.widgets.inactive.bg_fill = PANEL2;
    v.widgets.inactive.weak_bg_fill = rgba(0xffffff, 0.05);
    v.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, LINE);
    v.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, TEXT);
    v.widgets.hovered.bg_fill = rgb(0x24224a);
    v.widgets.hovered.weak_bg_fill = rgba(0xffffff, 0.09);
    v.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, rgb(0x4a45a0));
    v.widgets.hovered.fg_stroke = Stroke::new(1.5_f32, TEXT);
    v.widgets.active.bg_fill = rgb(0x2d2a5c);
    v.widgets.active.weak_bg_fill = rgba(0xffffff, 0.12);
    v.widgets.active.bg_stroke = Stroke::new(1.0_f32, VIOLET);
    v.widgets.active.fg_stroke = Stroke::new(2.0_f32, TEXT);
    v.widgets.open.bg_fill = PANEL2;
    v.widgets.open.weak_bg_fill = PANEL2;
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
