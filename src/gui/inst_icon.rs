//! The logo shown on each instance: the Minecraft block, the Blitz logo, or a picture of their own.

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::Path;

use eframe::egui::{self, TextureHandle};

use super::images::{color_image, decode_image};
use crate::app::Instance;

pub struct IconCache {
    block: TextureHandle,
    blitz: TextureHandle,
    /// Uploaded logos of single instances, by instance id (None: the file could not be read).
    per: RefCell<HashMap<String, Option<TextureHandle>>>,
    /// The uploaded logo for new instances (None inside: there is none).
    default_custom: RefCell<Option<Option<TextureHandle>>>,
}

fn load(ctx: &egui::Context, name: &str, bytes: &[u8]) -> Option<TextureHandle> {
    let img = decode_image(bytes, 128)?;
    Some(ctx.load_texture(name, color_image(&img), egui::TextureOptions::LINEAR))
}

impl IconCache {
    pub fn new(ctx: &egui::Context) -> IconCache {
        IconCache {
            block: load(ctx, "icon-block", include_bytes!("../../assets/block.png")).expect("embedded block"),
            blitz: load(ctx, "icon-blitz", include_bytes!("../../assets/logo.png")).expect("embedded logo"),
            per: RefCell::new(HashMap::new()),
            default_custom: RefCell::new(None),
        }
    }

    pub fn block(&self) -> TextureHandle {
        self.block.clone()
    }

    pub fn blitz(&self) -> TextureHandle {
        self.blitz.clone()
    }

    pub fn for_instance(&self, ctx: &egui::Context, inst_dir: &Path, inst: &Instance) -> TextureHandle {
        match inst.icon.as_str() {
            "blitz" => self.blitz(),
            "custom" => {
                let mut m = self.per.borrow_mut();
                let t = m.entry(inst.id.clone()).or_insert_with(|| {
                    let bytes = std::fs::read(inst_dir.join("icon.png")).ok()?;
                    load(ctx, &format!("icon-{}", inst.id), &bytes)
                });
                t.clone().unwrap_or_else(|| self.block())
            }
            _ => self.block(),
        }
    }

    /// The uploaded logo for new instances, if there is one.
    pub fn default_custom(&self, ctx: &egui::Context, path: &Path) -> Option<TextureHandle> {
        let mut d = self.default_custom.borrow_mut();
        d.get_or_insert_with(|| {
            let bytes = std::fs::read(path).ok()?;
            load(ctx, "icon-default-custom", &bytes)
        })
        .clone()
    }

    /// Forget the uploaded logo so it is read again (after a new upload).
    pub fn reload_default_custom(&self) {
        *self.default_custom.borrow_mut() = None;
    }
}
