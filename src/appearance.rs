//! Themes and the font choice: the data, the built-in themes, saving, and sharing a theme as a file.

use std::fs;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

use serde::de::Error as _;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// A colour without transparency, written as `#rrggbb` in files.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Rgb(pub [u8; 3]);

impl Rgb {
    pub const fn hex(h: u32) -> Rgb {
        Rgb([(h >> 16) as u8, (h >> 8) as u8, h as u8])
    }

    pub fn to_hex(self) -> String {
        format!("#{:02x}{:02x}{:02x}", self.0[0], self.0[1], self.0[2])
    }

    pub fn parse(s: &str) -> Option<Rgb> {
        let h = s.trim().trim_start_matches('#');
        if h.len() != 6 || !h.chars().all(|c| c.is_ascii_hexdigit()) {
            return None;
        }
        u32::from_str_radix(h, 16).ok().map(Rgb::hex)
    }

    /// How bright the colour looks, 0 (black) to 1 (white).
    pub fn luma(self) -> f32 {
        (0.2126 * self.0[0] as f32 + 0.7152 * self.0[1] as f32 + 0.0722 * self.0[2] as f32) / 255.0
    }
}

impl Serialize for Rgb {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&self.to_hex())
    }
}

impl<'de> Deserialize<'de> for Rgb {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Rgb, D::Error> {
        let s = String::deserialize(d)?;
        Rgb::parse(&s).ok_or_else(|| D::Error::custom("not a #rrggbb colour"))
    }
}

/// Every colour the app is drawn with.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Colors {
    /// The page behind everything.
    pub background: Rgb,
    /// The menu down the left side.
    pub sidebar: Rgb,
    /// Cards and panels.
    pub panel: Rgb,
    /// Raised things: hovered rows, menus, chips.
    pub panel_alt: Rgb,
    /// Text boxes and dark inset areas.
    pub input: Rgb,
    pub border: Rgb,
    pub dialog_border: Rgb,
    pub text: Rgb,
    pub muted: Rgb,
    /// Text on top of the main colour (on buttons).
    pub on_primary: Rgb,
    /// Buttons, switches and highlights.
    pub primary: Rgb,
    /// Names, links and small highlights.
    pub accent: Rgb,
    pub blue: Rgb,
    pub red: Rgb,
    pub green: Rgb,
    pub amber: Rgb,
    pub danger: Rgb,
    /// The tint laid over things when you hover them (white on dark themes, black on light ones).
    pub overlay: Rgb,
}

impl Default for Colors {
    fn default() -> Colors {
        blitz().colors
    }
}

/// One colour of a gradient and the side it comes from.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Source {
    pub color: Rgb,
    /// Degrees, like a compass: 0 comes from the top, 90 from the right, 180 from the bottom, 270 from the left.
    pub angle: f32,
    /// How quickly the colour fades away from its side. 1 is an even blend; higher keeps it near its edge.
    pub strength: f32,
}

impl Default for Source {
    fn default() -> Source {
        Source { color: Rgb::hex(0x8b5cf6), angle: 0.0, strength: 1.0 }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Theme {
    pub id: String,
    pub name: String,
    pub colors: Colors,
    /// When set, the page background is this gradient instead of the plain colour.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub background_gradient: Option<Vec<Source>>,
    /// The same for the sidebar.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sidebar_gradient: Option<Vec<Source>>,
}

impl Default for Theme {
    fn default() -> Theme {
        blitz()
    }
}

impl Theme {
    pub fn is_builtin(&self) -> bool {
        !self.id.starts_with("custom-")
    }

    /// Light themes need the light base look for the parts that aren't painted by Blitz itself.
    pub fn is_light(&self) -> bool {
        self.colors.panel.luma() > 0.55
    }
}

pub const MAX_SOURCES: usize = 12;

static COUNTER: AtomicU64 = AtomicU64::new(0);

pub fn new_custom_id() -> String {
    let ms = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0);
    format!("custom-{}-{}", ms, COUNTER.fetch_add(1, Ordering::SeqCst))
}

/* ------------------------------------------------------------------ */
/* Built-in themes                                                     */
/* ------------------------------------------------------------------ */

#[allow(clippy::too_many_arguments)]
fn make(
    id: &str,
    name: &str,
    c: [u32; 18],
) -> Theme {
    let r = Rgb::hex;
    Theme {
        id: id.into(),
        name: name.into(),
        colors: Colors {
            background: r(c[0]),
            sidebar: r(c[1]),
            panel: r(c[2]),
            panel_alt: r(c[3]),
            input: r(c[4]),
            border: r(c[5]),
            dialog_border: r(c[6]),
            text: r(c[7]),
            muted: r(c[8]),
            on_primary: r(c[9]),
            primary: r(c[10]),
            accent: r(c[11]),
            blue: r(c[12]),
            red: r(c[13]),
            green: r(c[14]),
            amber: r(c[15]),
            danger: r(c[16]),
            overlay: r(c[17]),
        },
        background_gradient: None,
        sidebar_gradient: None,
    }
}

fn src(color: u32, angle: f32, strength: f32) -> Source {
    Source { color: Rgb::hex(color), angle, strength }
}

/// The original Blitz look.
pub fn blitz() -> Theme {
    make(
        "blitz",
        "Blitz",
        [
            0x0a0916, 0x0e0d20, 0x121127, 0x1a1936, 0x060510, 0x2a2852, 0x3a3680, 0xefeeff, 0x9a97c4, 0xffffff, 0x8b5cf6,
            0xb79cff, 0x4f7cff, 0xff3b5c, 0x59e0a0, 0xffc857, 0xff5470, 0xffffff,
        ],
    )
}

pub fn builtin() -> Vec<Theme> {
    let mut aurora = make(
        "aurora",
        "Aurora",
        [
            0x07101a, 0x0a1422, 0x0f1a2a, 0x17263c, 0x050b13, 0x233a57, 0x33577f, 0xeafcff, 0x8aa9c4, 0x03211e, 0x14b8a6,
            0x5eead4, 0x38bdf8, 0xff4d6d, 0x4ade80, 0xfacc15, 0xff5470, 0xffffff,
        ],
    );
    aurora.background_gradient = Some(vec![src(0x0b4a52, 315.0, 1.4), src(0x3a1d6e, 135.0, 1.4)]);
    aurora.sidebar_gradient = Some(vec![src(0x0a1c30, 0.0, 1.0), src(0x0a2f3a, 180.0, 1.0)]);

    let mut sunset = make(
        "sunset",
        "Sunset",
        [
            0x14080f, 0x1b0b14, 0x241019, 0x33182a, 0x0d0408, 0x55283d, 0x7a3a55, 0xfff1ea, 0xd2a19c, 0x2a0e02, 0xf97316,
            0xfdba74, 0xf472b6, 0xef4444, 0x84cc16, 0xfbbf24, 0xff5470, 0xffffff,
        ],
    );
    sunset.background_gradient = Some(vec![src(0x3b0f3f, 0.0, 1.2), src(0x7c2d12, 180.0, 1.2), src(0x1a0b2e, 270.0, 1.6)]);
    sunset.sidebar_gradient = Some(vec![src(0x2a0f24, 0.0, 1.0), src(0x3b1a14, 180.0, 1.0)]);

    vec![
        blitz(),
        make(
            "midnight",
            "Midnight",
            [
                0x070b17, 0x0a1124, 0x0e172b, 0x15223d, 0x050914, 0x22335a, 0x2f4a85, 0xe8f0ff, 0x8fa3c7, 0xffffff, 0x3b82f6,
                0x7fb2ff, 0x60a5fa, 0xff4d6d, 0x4ade80, 0xfbbf24, 0xff5470, 0xffffff,
            ],
        ),
        make(
            "crimson",
            "Crimson",
            [
                0x12070a, 0x190a0e, 0x1f0d12, 0x2c131a, 0x0b0405, 0x4a1f2a, 0x6b2a3b, 0xfff0f2, 0xc79aa3, 0xffffff, 0xe11d48,
                0xff8fa6, 0xfb7185, 0xff3b5c, 0x4ade80, 0xfbbf24, 0xff6b81, 0xffffff,
            ],
        ),
        make(
            "forest",
            "Forest",
            [
                0x07110b, 0x0b1810, 0x0f1f15, 0x16301f, 0x040a06, 0x244433, 0x33664a, 0xeafff1, 0x8fc4a0, 0x052e16, 0x22c55e,
                0x86efac, 0x38bdf8, 0xf87171, 0x4ade80, 0xfacc15, 0xff5470, 0xffffff,
            ],
        ),
        make(
            "ocean",
            "Ocean",
            [
                0x06141a, 0x081b23, 0x0c2530, 0x12384a, 0x040d11, 0x1c4f63, 0x2a7791, 0xe6fbff, 0x86b8c7, 0x042f3a, 0x06b6d4,
                0x67e8f9, 0x60a5fa, 0xfb7185, 0x34d399, 0xfbbf24, 0xff5470, 0xffffff,
            ],
        ),
        make(
            "amoled",
            "Pure black",
            [
                0x000000, 0x000000, 0x0b0b0b, 0x161616, 0x000000, 0x262626, 0x3a3a3a, 0xf5f5f5, 0x9a9a9a, 0xffffff, 0x8b5cf6,
                0xb79cff, 0x4f7cff, 0xff3b5c, 0x59e0a0, 0xffc857, 0xff5470, 0xffffff,
            ],
        ),
        make(
            "light",
            "Daylight",
            [
                0xf4f3fb, 0xffffff, 0xffffff, 0xecebf7, 0xf0effa, 0xd9d7ee, 0xc5c2e6, 0x1b1a2e, 0x6a6890, 0xffffff, 0x7c3aed,
                0x6d28d9, 0x2563eb, 0xe11d48, 0x16a34a, 0xd97706, 0xdc2626, 0x000000,
            ],
        ),
        aurora,
        sunset,
    ]
}

/* ------------------------------------------------------------------ */
/* Saved choices                                                       */
/* ------------------------------------------------------------------ */

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Appearance {
    /// The id of the theme in use.
    pub theme: String,
    /// The id of the font in use.
    pub font: String,
    /// Themes the person made or imported.
    pub custom: Vec<Theme>,
    /// The logo new instances start with: `block`, `blitz` or `custom` (the uploaded picture).
    pub icon: String,
}

impl Default for Appearance {
    fn default() -> Appearance {
        Appearance { theme: "blitz".into(), font: "default".into(), custom: Vec::new(), icon: ICON_BLOCK.into() }
    }
}

impl Appearance {
    pub fn load(root: &Path) -> Appearance {
        let Ok(b) = fs::read(root.join("appearance.json")) else { return Appearance::default() };
        let mut a: Appearance = serde_json::from_slice(&b).unwrap_or_default();
        a.custom.truncate(200);
        if ![ICON_BLOCK, ICON_BLITZ, ICON_CUSTOM].contains(&a.icon.as_str()) {
            a.icon = ICON_BLOCK.into();
        }
        for t in a.custom.iter_mut() {
            sanitize(t);
            if !t.id.starts_with("custom-") {
                t.id = new_custom_id();
            }
        }
        a
    }

    pub fn save(&self, root: &Path) {
        if let Ok(b) = serde_json::to_vec_pretty(self) {
            let _ = fs::write(root.join("appearance.json"), b);
        }
    }

    pub fn all(&self) -> Vec<Theme> {
        let mut v = builtin();
        v.extend(self.custom.iter().cloned());
        v
    }

    /// The theme in use (the original look if the chosen one no longer exists).
    pub fn active(&self) -> Theme {
        self.all().into_iter().find(|t| t.id == self.theme).unwrap_or_else(blitz)
    }

    pub fn custom_mut(&mut self, id: &str) -> Option<&mut Theme> {
        self.custom.iter_mut().find(|t| t.id == id)
    }
}

/* ------------------------------------------------------------------ */
/* Instance logo                                                       */
/* ------------------------------------------------------------------ */

pub const ICON_BLOCK: &str = "block";
pub const ICON_BLITZ: &str = "blitz";
pub const ICON_CUSTOM: &str = "custom";

/// Where the uploaded logo for new instances is kept.
pub fn custom_icon_path(root: &Path) -> std::path::PathBuf {
    root.join("default-icon.png")
}

/// Turn any picture into the logo file: cut to a centred square, 128x128, saved as PNG.
pub fn square_icon(bytes: &[u8]) -> Result<image::DynamicImage, String> {
    if bytes.len() > 16 * 1024 * 1024 {
        return Err("That picture is too big. Pick one under 16 MB.".into());
    }
    let img = image::load_from_memory(bytes).map_err(|_| "Blitz could not read that file as a picture (use PNG, JPG, WebP or GIF).".to_string())?;
    let (w, h) = (img.width(), img.height());
    if w == 0 || h == 0 {
        return Err("That picture is empty.".into());
    }
    let s = w.min(h);
    Ok(img.crop_imm((w - s) / 2, (h - s) / 2, s, s).resize_exact(128, 128, image::imageops::FilterType::Lanczos3))
}

pub fn save_custom_icon(root: &Path, bytes: &[u8]) -> Result<(), String> {
    let square = square_icon(bytes)?;
    square.save_with_format(custom_icon_path(root), image::ImageFormat::Png).map_err(|e| format!("Could not save the logo: {}", e))
}

/* ------------------------------------------------------------------ */
/* Theme files                                                         */
/* ------------------------------------------------------------------ */

#[derive(Serialize, Deserialize, Default)]
#[serde(default)]
struct ThemeFile {
    format: String,
    version: u32,
    theme: Theme,
}

fn sanitize_sources(v: &mut Option<Vec<Source>>) {
    if let Some(list) = v {
        list.truncate(MAX_SOURCES);
        for s in list.iter_mut() {
            s.angle = if s.angle.is_finite() { s.angle.rem_euclid(360.0) } else { 0.0 };
            s.strength = if s.strength.is_finite() { s.strength.clamp(0.2, 6.0) } else { 1.0 };
        }
        if list.is_empty() {
            *v = None;
        }
    }
}

fn sanitize(t: &mut Theme) {
    let name: String = t.name.trim().chars().filter(|c| !c.is_control()).take(40).collect();
    t.name = if name.is_empty() { "Imported theme".into() } else { name };
    sanitize_sources(&mut t.background_gradient);
    sanitize_sources(&mut t.sidebar_gradient);
}

/// A theme as the text of a shareable file.
pub fn export_json(t: &Theme) -> String {
    let mut t = t.clone();
    t.id = String::new();
    let f = ThemeFile { format: "blitz-theme".into(), version: 1, theme: t };
    serde_json::to_string_pretty(&f).unwrap_or_default()
}

/// Read a theme file. The theme gets a fresh id so it can never replace one of the built-in themes.
pub fn import_json(text: &str) -> Result<Theme, String> {
    if text.len() > 256 * 1024 {
        return Err("That file is too big to be a Blitz theme.".into());
    }
    let f: ThemeFile = serde_json::from_str(text).map_err(|_| "That file is not a Blitz theme.".to_string())?;
    if f.format != "blitz-theme" {
        return Err("That file is not a Blitz theme.".into());
    }
    if f.version > 1 {
        return Err("That theme was made with a newer Blitz. Update Blitz to use it.".into());
    }
    let mut t = f.theme;
    sanitize(&mut t);
    t.id = new_custom_id();
    Ok(t)
}

pub fn write_file(path: &Path, t: &Theme) -> Result<(), String> {
    fs::write(path, export_json(t)).map_err(|e| format!("Could not save the theme: {}", e))
}

pub fn read_file(path: &Path) -> Result<Theme, String> {
    match fs::metadata(path) {
        Ok(m) if m.len() > 256 * 1024 => return Err("That file is too big to be a Blitz theme.".into()),
        Err(e) => return Err(format!("Could not open the file: {}", e)),
        _ => {}
    }
    let text = fs::read_to_string(path).map_err(|_| "Could not read that file as text.".to_string())?;
    import_json(&text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colours_round_trip() {
        assert_eq!(Rgb::parse("#8B5CF6"), Some(Rgb::hex(0x8b5cf6)));
        assert_eq!(Rgb::parse("8b5cf6"), Some(Rgb::hex(0x8b5cf6)));
        assert_eq!(Rgb::parse("#12345"), None);
        assert_eq!(Rgb::parse("#gggggg"), None);
        assert_eq!(Rgb::hex(0x0a0916).to_hex(), "#0a0916");
    }

    #[test]
    fn theme_file_round_trip_and_checks() {
        let mut t = builtin().into_iter().find(|t| t.id == "aurora").unwrap();
        t.name = "  Mine  ".into();
        let text = export_json(&t);
        let back = import_json(&text).unwrap();
        assert!(back.id.starts_with("custom-"));
        assert_eq!(back.name, "Mine");
        assert_eq!(back.colors, t.colors);
        assert_eq!(back.background_gradient, t.background_gradient);
        assert!(import_json("{\"format\":\"nope\"}").is_err());
        assert!(import_json("not json").is_err());
        // hostile numbers are tamed
        let bad = text.replace("315.0", "-45.0").replace("1.4", "999.0");
        let t2 = import_json(&bad).unwrap();
        for s in t2.background_gradient.unwrap() {
            assert!((0.0..360.0).contains(&s.angle));
            assert!(s.strength <= 6.0);
        }
    }

    #[test]
    fn an_uploaded_logo_becomes_a_square_png() {
        let root = std::env::temp_dir().join(format!("blitz-icon-test-{}", std::process::id()));
        let _ = fs::create_dir_all(&root);
        let wide = image::RgbaImage::from_pixel(300, 200, image::Rgba([200, 30, 30, 255]));
        let mut png = Vec::new();
        image::DynamicImage::ImageRgba8(wide).write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png).unwrap();
        save_custom_icon(&root, &png).unwrap();
        let back = image::open(custom_icon_path(&root)).unwrap();
        assert_eq!((back.width(), back.height()), (128, 128));
        assert!(save_custom_icon(&root, b"not a picture").is_err());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn built_in_ids_are_unique_and_never_custom() {
        let all = builtin();
        for (i, a) in all.iter().enumerate() {
            assert!(a.is_builtin());
            assert!(all.iter().skip(i + 1).all(|b| b.id != a.id));
        }
    }
}
