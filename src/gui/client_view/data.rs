//! Everything about the client that can be customised: the settings, their defaults,
//! the table of modules and keybinds, and saving to / loading from disk.

use std::collections::BTreeMap;
use std::path::Path;

use serde::{Deserialize, Serialize};

pub type Rgb = [u8; 3];

/* ------------------------------------------------------------------ */
/* Module table                                                        */
/* ------------------------------------------------------------------ */

pub enum OptKind {
    Toggle(bool),
    /// Labels and the default index.
    Choice(&'static [&'static str], usize),
    /// Min, max, default.
    Slider(f32, f32, f32),
}

pub struct OptDef {
    pub key: &'static str,
    pub label: &'static str,
    pub kind: OptKind,
}

pub struct ModuleDef {
    pub id: &'static str,
    pub name: &'static str,
    pub desc: &'static str,
    /// Index into [`CATS`].
    pub cat: usize,
    /// Drawn on the HUD (so it has a position, size and text colour).
    pub hud: bool,
    pub on: bool,
    pub x: f32,
    pub y: f32,
    /// A tint colour that is not HUD text (block outline, hit colour).
    pub has_color: bool,
    pub opts: &'static [OptDef],
}

pub const CATS: [&str; 5] = ["Info", "Combat", "Movement", "Visual", "Utility"];

const fn t(key: &'static str, label: &'static str, d: bool) -> OptDef {
    OptDef { key, label, kind: OptKind::Toggle(d) }
}
const fn ch(key: &'static str, label: &'static str, items: &'static [&'static str], d: usize) -> OptDef {
    OptDef { key, label, kind: OptKind::Choice(items, d) }
}
const fn sl(key: &'static str, label: &'static str, lo: f32, hi: f32, d: f32) -> OptDef {
    OptDef { key, label, kind: OptKind::Slider(lo, hi, d) }
}
#[allow(clippy::too_many_arguments)]
const fn hud(id: &'static str, name: &'static str, desc: &'static str, cat: usize, on: bool, x: f32, y: f32, opts: &'static [OptDef]) -> ModuleDef {
    ModuleDef { id, name, desc, cat, hud: true, on, x, y, has_color: false, opts }
}
const fn fx(id: &'static str, name: &'static str, desc: &'static str, cat: usize, on: bool, opts: &'static [OptDef]) -> ModuleDef {
    ModuleDef { id, name, desc, cat, hud: false, on, x: 0.0, y: 0.0, has_color: false, opts }
}
const fn tint(id: &'static str, name: &'static str, desc: &'static str, cat: usize, on: bool, opts: &'static [OptDef]) -> ModuleDef {
    ModuleDef { id, name, desc, cat, hud: false, on, x: 0.0, y: 0.0, has_color: true, opts }
}

pub static MODULES: &[ModuleDef] = &[
    // ---- Info ----
    hud("fps", "FPS display", "Your current frame rate.", 0, true, 0.02, 0.03, &[
        ch("format", "Format", &["144 FPS", "FPS: 144", "[144]"], 0),
        t("avg", "Show average", false),
    ]),
    hud("cps", "CPS counter", "Clicks per second.", 0, true, 0.02, 0.11, &[
        ch("buttons", "Buttons", &["Left", "Left + Right"], 1),
        t("label", "Show label", true),
    ]),
    hud("ping", "Ping display", "Latency to the server.", 0, false, 0.02, 0.19, &[
        ch("style", "Style", &["42 ms", "Ping: 42"], 0),
    ]),
    hud("coords", "Coordinates", "Position in the world.", 0, true, 0.02, 0.27, &[
        t("y", "Show Y", true),
        sl("dec", "Decimals", 0.0, 3.0, 1.0),
        t("biome", "Show biome", false),
    ]),
    hud("direction", "Direction", "Which way you are facing.", 0, false, 0.44, 0.03, &[
        ch("style", "Style", &["Compass", "Facing text"], 0),
    ]),
    hud("clock", "Clock", "Real-world time.", 0, false, 0.88, 0.03, &[
        ch("fmt", "Format", &["24 hour", "12 hour"], 0),
        t("sec", "Show seconds", false),
    ]),
    hud("memory", "Memory usage", "Game memory in use.", 0, false, 0.02, 0.35, &[
        ch("unit", "Unit", &["MB", "GB"], 0),
        t("pct", "Show percent", true),
    ]),
    hud("speed", "Speed", "How fast you are moving.", 0, false, 0.02, 0.43, &[
        ch("unit", "Unit", &["blocks/s", "km/h"], 0),
    ]),
    hud("day", "Day counter", "How many days the world has run.", 0, false, 0.88, 0.11, &[]),
    hud("server", "Server address", "The server you are on.", 0, false, 0.40, 0.92, &[]),
    // ---- Combat ----
    hud("combo", "Combo counter", "Consecutive hits you land.", 1, false, 0.44, 0.40, &[
        t("reset", "Reset when hit", true),
        sl("timeout", "Timeout (s)", 1.0, 10.0, 3.0),
    ]),
    hud("reach", "Reach display", "Distance of your last hit.", 1, false, 0.44, 0.47, &[
        sl("dec", "Decimals", 0.0, 2.0, 2.0),
    ]),
    hud("armor", "Armor status", "Durability of worn armor.", 1, true, 0.87, 0.45, &[
        ch("layout", "Layout", &["Vertical", "Horizontal"], 0),
        ch("mode", "Show", &["Number", "Percent", "Bar"], 1),
    ]),
    hud("potions", "Potion effects", "Active effects and timers.", 1, false, 0.84, 0.19, &[
        t("timer", "Show timer", true),
        t("ambient", "Hide beacon effects", false),
    ]),
    tint("hitcolor", "Hit color", "Tints enemies when you hit them.", 1, false, &[
        sl("alpha", "Strength", 0.1, 1.0, 0.5),
    ]),
    // ---- Movement ----
    hud("keystrokes", "Keystrokes", "Movement keys and mouse buttons.", 2, true, 0.02, 0.60, &[
        ch("layout", "Layout", &["WASD", "WASD + Space", "WASD + Mouse"], 1),
        sl("size", "Key size", 20.0, 40.0, 28.0),
        t("fade", "Fade animation", true),
    ]),
    hud("sprint", "Toggle sprint", "Keep sprinting without holding the key.", 2, true, 0.02, 0.92, &[
        t("status", "Show status text", true),
        t("sneak", "Also toggle sneak", false),
    ]),
    fx("zoom", "Zoom", "Hold a key to zoom in.", 2, true, &[
        sl("factor", "Zoom factor", 1.5, 10.0, 4.0),
        t("smooth", "Smooth zoom", true),
        sl("smoothness", "Smoothness", 1.0, 10.0, 5.0),
        t("scroll", "Scroll to adjust", true),
        t("cinematic", "Cinematic camera", false),
    ]),
    fx("freelook", "Freelook", "Look around without turning.", 2, false, &[
        t("invert", "Invert Y", false),
        sl("sens", "Sensitivity", 0.2, 2.0, 1.0),
    ]),
    // ---- Visual ----
    fx("timechanger", "Time changer", "Pick the time of day (visual only).", 3, false, &[
        ch("time", "Time", &["Day", "Noon", "Sunset", "Night", "Midnight"], 1),
        t("freeze", "Freeze time", true),
    ]),
    fx("weather", "Weather changer", "Force the weather (visual only).", 3, false, &[
        ch("weather", "Weather", &["Clear", "Rain", "Thunder"], 0),
    ]),
    fx("lowfire", "Low fire", "Lower the fire overlay.", 3, false, &[
        sl("height", "Fire height", 0.1, 1.0, 0.4),
        t("hide", "Hide completely", false),
    ]),
    fx("hurtcam", "Hurt camera", "Tame the camera shake when hit.", 3, false, &[
        sl("amount", "Intensity", 0.0, 1.0, 0.3),
        t("off", "Disable shake", false),
    ]),
    tint("outline", "Block outline", "Colour and width of the outline.", 3, false, &[
        sl("width", "Width", 1.0, 6.0, 2.0),
        t("chroma", "Rainbow", false),
    ]),
    fx("particles", "Particle multiplier", "More (or fewer) hit particles.", 3, false, &[
        sl("mult", "Multiplier", 0.5, 5.0, 2.0),
        t("crit", "Always show crits", false),
    ]),
    fx("animations", "Old animations", "Classic 1.7-style animations.", 3, false, &[
        t("block", "Sword blocking", true),
        t("bow", "Bow pullback", true),
        t("eat", "Eating / drinking", false),
    ]),
    // ---- Utility ----
    hud("scoreboard", "Scoreboard", "Restyle the server scoreboard.", 4, false, 0.84, 0.30, &[
        t("numbers", "Hide red numbers", true),
    ]),
    fx("chat", "Chat tweaks", "Timestamps and compact chat.", 4, false, &[
        t("time", "Timestamps", true),
        t("compact", "Compact messages", false),
        sl("opacity", "Background opacity", 0.0, 1.0, 0.5),
        t("keep", "Keep history after death", true),
    ]),
    fx("screenshot", "Quick screenshot", "One key to capture and copy.", 4, false, &[
        t("clipboard", "Copy to clipboard", true),
        t("hidehud", "Hide HUD in shot", false),
    ]),
    fx("nametag", "Nametags", "Tweak nametags above players.", 4, false, &[
        t("own", "Show your own", false),
        t("bg", "Background", true),
        sl("scale", "Scale", 0.5, 2.0, 1.0),
    ]),
];

pub fn def(id: &str) -> Option<&'static ModuleDef> {
    MODULES.iter().find(|d| d.id == id)
}

/* ------------------------------------------------------------------ */
/* Keybind table                                                       */
/* ------------------------------------------------------------------ */

/// (id, label, default key name).
pub const KEYS: &[(&str, &str, &str)] = &[
    ("menu", "Open client menu", "Insert"),
    ("hud", "Open HUD editor", "H"),
    ("zoom", "Zoom", "C"),
    ("freelook", "Freelook", "V"),
    ("sprint", "Toggle sprint", "R"),
    ("sneak", "Toggle sneak", "G"),
    ("hidehud", "Hide / show HUD", "F1"),
    ("shot", "Quick screenshot", "F2"),
    ("perspective", "Change perspective", "F5"),
    ("timecycle", "Cycle time of day", "F8"),
];

/* ------------------------------------------------------------------ */
/* Settings                                                            */
/* ------------------------------------------------------------------ */

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Appearance {
    pub accent: Rgb,
    pub text_color: Rgb,
    pub chroma: bool,
    pub chroma_speed: f32,
    pub hud_scale: f32,
    pub hud_opacity: f32,
    pub font: usize,
    pub text_shadow: bool,
    pub bg: bool,
    pub bg_color: Rgb,
    pub bg_opacity: f32,
    pub corner: f32,
    pub padding: f32,
    pub border: bool,
    pub border_color: Rgb,
    pub border_width: f32,
    pub snap_grid: bool,
    pub grid_size: f32,
    pub show_guides: bool,
    pub menu_blur: bool,
    pub menu_anim: bool,
}

impl Default for Appearance {
    fn default() -> Self {
        Appearance {
            accent: [240, 52, 95],
            text_color: [255, 255, 255],
            chroma: false,
            chroma_speed: 1.0,
            hud_scale: 1.0,
            hud_opacity: 1.0,
            font: 1,
            text_shadow: true,
            bg: true,
            bg_color: [0, 0, 0],
            bg_opacity: 0.45,
            corner: 4.0,
            padding: 5.0,
            border: false,
            border_color: [255, 255, 255],
            border_width: 1.0,
            snap_grid: true,
            grid_size: 8.0,
            show_guides: true,
            menu_blur: true,
            menu_anim: true,
        }
    }
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Crosshair {
    pub enabled: bool,
    pub style: usize,
    pub color: Rgb,
    pub opacity: f32,
    pub size: f32,
    pub thickness: f32,
    pub gap: f32,
    pub t_shape: bool,
    pub center_dot: bool,
    pub dot_size: f32,
    pub outline: bool,
    pub outline_color: Rgb,
    pub outline_width: f32,
    pub dynamic: bool,
    pub dynamic_amount: f32,
    pub hit_flash: bool,
    pub hit_color: Rgb,
    pub hide_third_person: bool,
}

pub const CROSS_STYLES: [&str; 5] = ["Cross", "Dot", "Circle", "Square", "Diamond"];

impl Default for Crosshair {
    fn default() -> Self {
        Crosshair {
            enabled: true,
            style: 0,
            color: [255, 255, 255],
            opacity: 1.0,
            size: 6.0,
            thickness: 1.5,
            gap: 3.0,
            t_shape: false,
            center_dot: false,
            dot_size: 2.0,
            outline: true,
            outline_color: [0, 0, 0],
            outline_width: 0.8,
            dynamic: false,
            dynamic_amount: 6.0,
            hit_flash: true,
            hit_color: [255, 59, 92],
            hide_third_person: true,
        }
    }
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Controls {
    pub raw_input: bool,
    pub sensitivity: f32,
    pub zoom_scales_sens: bool,
    pub invert_scroll: bool,
}

impl Default for Controls {
    fn default() -> Self {
        Controls { raw_input: true, sensitivity: 100.0, zoom_scales_sens: true, invert_scroll: false }
    }
}

pub const FPS_CAPS: [&str; 8] = ["30", "60", "90", "120", "144", "165", "240", "Unlimited"];

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Perf {
    pub fps_cap: usize,
    pub vsync: bool,
    pub unfocused_limit: bool,
    pub unfocused_fps: f32,
    pub render_distance: f32,
    pub sim_distance: f32,
    pub entity_distance: f32,
    pub entity_cull: bool,
    pub particles: usize,
    pub clouds: usize,
    pub smooth_light: usize,
    pub biome_blend: f32,
    pub mipmap: f32,
    pub fast_math: bool,
    pub anim_water: bool,
    pub anim_lava: bool,
    pub anim_fire: bool,
    pub anim_portal: bool,
    pub fov: f32,
    pub fov_effects: bool,
    pub gui_scale: usize,
    pub brightness: f32,
    pub view_bobbing: bool,
}

impl Default for Perf {
    fn default() -> Self {
        Perf {
            fps_cap: 7,
            vsync: false,
            unfocused_limit: true,
            unfocused_fps: 20.0,
            render_distance: 12.0,
            sim_distance: 10.0,
            entity_distance: 100.0,
            entity_cull: true,
            particles: 0,
            clouds: 1,
            smooth_light: 2,
            biome_blend: 5.0,
            mipmap: 4.0,
            fast_math: true,
            anim_water: true,
            anim_lava: true,
            anim_fire: true,
            anim_portal: true,
            fov: 70.0,
            fov_effects: true,
            gui_scale: 0,
            brightness: 50.0,
            view_bobbing: true,
        }
    }
}

impl Perf {
    /// "Max FPS", "Balanced" or "Quality" in one click.
    pub fn preset(which: usize) -> Perf {
        let mut p = Perf::default();
        match which {
            0 => {
                p.render_distance = 8.0;
                p.sim_distance = 6.0;
                p.entity_distance = 60.0;
                p.particles = 2;
                p.clouds = 2;
                p.smooth_light = 0;
                p.biome_blend = 1.0;
                p.mipmap = 0.0;
                p.anim_water = false;
                p.anim_lava = false;
                p.anim_fire = false;
                p.anim_portal = false;
            }
            2 => {
                p.render_distance = 24.0;
                p.sim_distance = 16.0;
                p.entity_distance = 200.0;
                p.clouds = 0;
                p.biome_blend = 9.0;
                p.fps_cap = 4;
                p.vsync = true;
            }
            _ => {}
        }
        p
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub struct ModuleCfg {
    pub enabled: bool,
    pub x: f32,
    pub y: f32,
    pub scale: f32,
    pub opacity: f32,
    pub custom_color: bool,
    pub color: Rgb,
    /// 0 = follow the global setting, 1 = always on, 2 = always off.
    pub bg: usize,
    pub shadow: usize,
    pub opts: BTreeMap<String, f32>,
}

impl ModuleCfg {
    pub fn for_def(d: &ModuleDef) -> ModuleCfg {
        ModuleCfg {
            enabled: d.on,
            x: d.x,
            y: d.y,
            scale: 1.0,
            opacity: 1.0,
            custom_color: d.has_color,
            color: if d.id == "hitcolor" { [255, 59, 92] } else { [255, 255, 255] },
            bg: 0,
            shadow: 0,
            opts: BTreeMap::new(),
        }
    }

    pub fn opt(&self, id: &str, key: &str) -> f32 {
        if let Some(v) = self.opts.get(key) {
            return *v;
        }
        def(id)
            .and_then(|d| d.opts.iter().find(|o| o.key == key))
            .map(|o| match o.kind {
                OptKind::Toggle(b) => b as u8 as f32,
                OptKind::Choice(_, i) => i as f32,
                OptKind::Slider(_, _, d) => d,
            })
            .unwrap_or(0.0)
    }
    pub fn optb(&self, id: &str, key: &str) -> bool {
        self.opt(id, key) > 0.5
    }
    pub fn opti(&self, id: &str, key: &str) -> usize {
        self.opt(id, key).round().max(0.0) as usize
    }
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub appearance: Appearance,
    pub crosshair: Crosshair,
    pub controls: Controls,
    pub perf: Perf,
    /// Which optimization mods the launcher installs next to the client (see blitzclient.rs).
    pub optimize: crate::blitzclient::Optimize,
    pub keys: BTreeMap<String, String>,
    pub modules: BTreeMap<String, ModuleCfg>,
}

impl Default for Config {
    fn default() -> Self {
        let mut c = Config {
            appearance: Appearance::default(),
            crosshair: Crosshair::default(),
            controls: Controls::default(),
            perf: Perf::default(),
            optimize: Default::default(),
            keys: BTreeMap::new(),
            modules: BTreeMap::new(),
        };
        c.normalize();
        c
    }
}

impl Config {
    /// Fill in anything missing (new modules or keybinds added by an update, or an old file).
    pub fn normalize(&mut self) {
        for d in MODULES {
            self.modules.entry(d.id.to_string()).or_insert_with(|| ModuleCfg::for_def(d));
        }
        self.modules.retain(|k, _| def(k).is_some());
        for (id, _, key) in KEYS {
            self.keys.entry(id.to_string()).or_insert_with(|| key.to_string());
        }
    }

    pub fn enabled_count(&self) -> usize {
        self.modules.values().filter(|m| m.enabled).count()
    }
}

/* ------------------------------------------------------------------ */
/* Profiles and saving                                                 */
/* ------------------------------------------------------------------ */

#[derive(Clone, Serialize, Deserialize)]
pub struct Profile {
    pub name: String,
    pub cfg: Config,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Store {
    pub active: usize,
    pub profiles: Vec<Profile>,
}

impl Store {
    pub fn fresh() -> Store {
        Store { active: 0, profiles: vec![Profile { name: "Default".into(), cfg: Config::default() }] }
    }

    pub fn cfg(&self) -> &Config {
        &self.profiles[self.active].cfg
    }
    pub fn cfg_mut(&mut self) -> &mut Config {
        &mut self.profiles[self.active].cfg
    }

    pub fn load(path: &Path) -> Store {
        let Ok(text) = std::fs::read_to_string(path) else { return Store::fresh() };
        let Ok(mut s) = serde_json::from_str::<Store>(&text) else { return Store::fresh() };
        if s.profiles.is_empty() {
            return Store::fresh();
        }
        for p in s.profiles.iter_mut() {
            p.cfg.normalize();
        }
        s.active = s.active.min(s.profiles.len() - 1);
        s
    }

    /// Write via a temporary file so a crash never leaves a half-written settings file.
    pub fn save(&self, path: &Path) {
        let Ok(json) = serde_json::to_string_pretty(self) else { return };
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let tmp = path.with_extension("json.tmp");
        if std::fs::write(&tmp, json).is_ok() {
            let _ = std::fs::rename(&tmp, path);
        }
    }

    /// A name not yet used by another profile.
    pub fn unique_name(&self, base: &str) -> String {
        if !self.profiles.iter().any(|p| p.name == base) {
            return base.to_string();
        }
        let mut n = 2;
        loop {
            let cand = format!("{} {}", base, n);
            if !self.profiles.iter().any(|p| p.name == cand) {
                return cand;
            }
            n += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn config_round_trips() {
        let c = Config::default();
        let json = serde_json::to_string(&c).unwrap();
        let back: Config = serde_json::from_str(&json).unwrap();
        assert_eq!(back.modules.len(), MODULES.len());
        assert_eq!(back.keys.len(), KEYS.len());
    }

    #[test]
    fn old_or_partial_files_still_load() {
        // a file written before most settings existed
        let mut c: Config = serde_json::from_str(r#"{"crosshair":{"style":2}}"#).unwrap();
        c.normalize();
        assert_eq!(c.crosshair.style, 2);
        assert_eq!(c.modules.len(), MODULES.len());
        assert!(c.keys.contains_key("zoom"));
    }

    #[test]
    fn module_options_fall_back_to_defaults() {
        let c = Config::default();
        let m = &c.modules["keystrokes"];
        assert_eq!(m.opti("keystrokes", "layout"), 1);
        assert!((m.opt("keystrokes", "size") - 28.0).abs() < 0.01);
    }

    #[test]
    fn module_ids_are_unique() {
        let mut ids: Vec<_> = MODULES.iter().map(|d| d.id).collect();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), MODULES.len());
    }

    /// The in-game mod (blitz-client/) reads these exact field names. Renaming one here without
    /// updating Config.java would silently break that setting in game.
    #[test]
    fn json_matches_what_the_game_mod_reads() {
        let mut c = Config::default();
        c.modules.get_mut("fps").unwrap().opts.insert("format".into(), 2.0);
        let v: serde_json::Value = serde_json::to_value(&c).unwrap();
        // optional dump so the Java side can be tested against the real thing
        if let Ok(path) = std::env::var("BLITZ_DUMP_CONFIG") {
            std::fs::write(path, serde_json::to_string_pretty(&v).unwrap()).unwrap();
        }
        for k in ["accent", "text_color", "chroma", "chroma_speed", "hud_scale", "hud_opacity", "text_shadow", "bg", "bg_color", "bg_opacity", "padding", "border", "border_color", "border_width"] {
            assert!(v["appearance"].get(k).is_some(), "appearance.{k}");
        }
        assert_eq!(v["appearance"]["text_color"].as_array().unwrap().len(), 3);
        for k in ["enabled", "style", "color", "opacity", "size", "thickness", "gap", "t_shape", "center_dot", "dot_size", "outline", "outline_color", "outline_width", "dynamic", "dynamic_amount", "hit_flash", "hit_color"] {
            assert!(v["crosshair"].get(k).is_some(), "crosshair.{k}");
        }
        for id in ["fps", "cps", "coords", "direction", "clock", "memory", "speed", "day", "armor", "potions", "combo", "reach", "keystrokes", "sprint", "zoom"] {
            let m = &v["modules"][id];
            for k in ["enabled", "x", "y", "scale", "opacity", "custom_color", "color", "bg", "shadow", "opts"] {
                assert!(m.get(k).is_some(), "modules.{id}.{k}");
            }
        }
        assert_eq!(v["modules"]["fps"]["opts"]["format"].as_f64(), Some(2.0));
        for k in ["menu", "zoom", "sprint"] {
            assert!(v["keys"][k].is_string(), "keys.{k}");
        }
        // the launcher reads the optimization choices back out of the same document it hands to the game
        let o = crate::blitzclient::optimize_from_settings(&serde_json::to_string(&v).unwrap());
        assert!(o.enabled && o.renderer == 0 && o.mods.is_empty());
    }
}
