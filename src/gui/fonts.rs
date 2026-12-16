//! The fonts people can pick in Settings > Customize > Appearance.
//! The default (Poppins) is loaded by `theme`; everything here is the optional list.

use eframe::egui::FontFamily;

pub const DEFAULT_ID: &str = "default";

pub struct Choice {
    pub id: &'static str,
    pub name: &'static str,
    /// A short word shown beside the name.
    pub kind: &'static str,
    pub regular: &'static [u8],
    pub bold: &'static [u8],
}

macro_rules! font {
    ($id:literal, $name:literal, $kind:literal, $r:literal, $b:literal) => {
        Choice {
            id: $id,
            name: $name,
            kind: $kind,
            regular: include_bytes!(concat!("../../assets/fonts/extra/", $r)),
            bold: include_bytes!(concat!("../../assets/fonts/extra/", $b)),
        }
    };
}

/// The Minecraft-style font, shown right under the default.
pub static MINECRAFT: Choice = font!("minecraft", "Minecraft", "Pixel", "monocraft-r.ttf", "monocraft-b.ttf");

/// Everything else, shown under the dividing line (kept in alphabetical order).
pub static MORE: [Choice; 15] = [
    font!("bebas", "Bebas Neue", "Display", "bebas-r.otf", "bebas-b.otf"),
    font!("cantarell", "Cantarell", "Sans", "cantarell-r.otf", "cantarell-b.otf"),
    font!("comfortaa", "Comfortaa", "Rounded", "comfortaa-r.ttf", "comfortaa-b.ttf"),
    font!("dejavuserif", "DejaVu Serif", "Serif", "dejavuserif-r.ttf", "dejavuserif-b.ttf"),
    font!("dosis", "Dosis", "Rounded", "dosis-r.otf", "dosis-b.otf"),
    font!("hack", "Hack", "Mono", "hack-r.ttf", "hack-b.ttf"),
    font!("jetbrains", "JetBrains Mono", "Mono", "jetbrains-r.ttf", "jetbrains-b.ttf"),
    font!("libserif", "Liberation Serif", "Serif", "libserif-r.ttf", "libserif-b.ttf"),
    font!("lobster", "Lobster", "Script", "lobster-r.otf", "lobster-r.otf"),
    font!("montserrat", "Montserrat", "Sans", "montserrat-r.ttf", "montserrat-b.ttf"),
    font!("mononoki", "mononoki", "Mono", "mononoki-r.ttf", "mononoki-b.ttf"),
    font!("opensans", "Open Sans", "Sans", "opensans-r.ttf", "opensans-b.ttf"),
    font!("oxygen", "Oxygen", "Sans", "oxygen-r.ttf", "oxygen-b.ttf"),
    font!("quicksand", "Quicksand", "Rounded", "quicksand-r.ttf", "quicksand-b.ttf"),
    font!("roboto", "Roboto", "Sans", "roboto-r.ttf", "roboto-b.ttf"),
];

pub fn all() -> impl Iterator<Item = &'static Choice> {
    std::iter::once(&MINECRAFT).chain(MORE.iter())
}

pub fn find(id: &str) -> Option<&'static Choice> {
    all().find(|c| c.id == id)
}

/// A family that always draws in this font, used to show each name in its own typeface.
pub fn preview_family(id: &str) -> FontFamily {
    FontFamily::Name(format!("pv-{}", id).into())
}
