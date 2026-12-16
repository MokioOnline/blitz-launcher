//! Remote and embedded images: loaded on background threads, turned into textures on the UI thread.

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use eframe::egui;

use crate::app::App;

pub struct Rgba {
    pub w: usize,
    pub h: usize,
    pub pix: Vec<u8>,
}

pub fn decode_image(bytes: &[u8], max: u32) -> Option<Rgba> {
    let mut img = image::load_from_memory(bytes).ok()?;
    if max > 0 && (img.width() > max || img.height() > max) {
        img = img.resize(max, max, image::imageops::FilterType::Triangle);
    }
    let rgba = img.to_rgba8();
    Some(Rgba { w: rgba.width() as usize, h: rgba.height() as usize, pix: rgba.into_raw() })
}

pub fn color_image(img: &Rgba) -> egui::ColorImage {
    egui::ColorImage::from_rgba_unmultiplied([img.w, img.h], &img.pix)
}

enum Slot {
    Loading,
    Ready(Arc<Rgba>),
    Failed,
}

pub struct ImageCache {
    app: Arc<App>,
    ctx: egui::Context,
    max: u32,
    slots: Arc<Mutex<HashMap<String, Slot>>>,
    textures: RefCell<HashMap<String, egui::TextureHandle>>,
    inflight: Arc<AtomicUsize>,
}

impl ImageCache {
    pub fn new(app: Arc<App>, ctx: egui::Context, max: u32) -> ImageCache {
        ImageCache {
            app,
            ctx,
            max,
            slots: Arc::new(Mutex::new(HashMap::new())),
            textures: RefCell::new(HashMap::new()),
            inflight: Arc::new(AtomicUsize::new(0)),
        }
    }

    /// The decoded image if it has loaded, else None (and starts loading it).
    pub fn get_img(&self, key: &str) -> Option<Arc<Rgba>> {
        if key.is_empty() {
            return None;
        }
        {
            let mut m = self.slots.lock().unwrap();
            match m.get(key) {
                Some(Slot::Ready(i)) => return Some(i.clone()),
                Some(_) => return None,
                None => {}
            }
            if m.len() > 400 {
                // keep memory bounded
                m.clear();
                self.textures.borrow_mut().clear();
            }
            m.insert(key.to_string(), Slot::Loading);
        }
        let slots = self.slots.clone();
        let app = self.app.clone();
        let ctx = self.ctx.clone();
        let inflight = self.inflight.clone();
        let max = self.max;
        let key = key.to_string();
        std::thread::spawn(move || {
            loop {
                let cur = inflight.load(Ordering::SeqCst);
                if cur < 4 && inflight.compare_exchange(cur, cur + 1, Ordering::SeqCst, Ordering::SeqCst).is_ok() {
                    break;
                }
                std::thread::sleep(Duration::from_millis(40));
            }
            let res = app.fetch_remote(&key).ok().and_then(|b| decode_image(&b, max));
            inflight.fetch_sub(1, Ordering::SeqCst);
            let slot = match res {
                Some(i) => Slot::Ready(Arc::new(i)),
                None => Slot::Failed,
            };
            // an image that was forgotten while it loaded is dropped, not kept
            if let Some(s) = slots.lock().unwrap().get_mut(&key) {
                *s = slot;
            }
            ctx.request_repaint();
        });
        None
    }

    /// Forget every image that `keep` does not accept, freeing its pixels and its texture.
    pub fn retain(&self, keep: &dyn Fn(&str) -> bool) {
        self.slots.lock().unwrap().retain(|k, _| keep(k));
        self.textures.borrow_mut().retain(|k, _| keep(k));
    }

    /// Forget every image.
    pub fn clear(&self) {
        self.retain(&|_| false);
    }

    pub fn failed(&self, key: &str) -> bool {
        matches!(self.slots.lock().unwrap().get(key), Some(Slot::Failed))
    }

    /// A texture for the image, once it has loaded.
    pub fn get_tex(&self, key: &str) -> Option<egui::TextureHandle> {
        if let Some(t) = self.textures.borrow().get(key) {
            return Some(t.clone());
        }
        let img = self.get_img(key)?;
        let tex = self.ctx.load_texture(format!("img:{}", key), color_image(&img), egui::TextureOptions::LINEAR);
        self.textures.borrow_mut().insert(key.to_string(), tex.clone());
        Some(tex)
    }
}
