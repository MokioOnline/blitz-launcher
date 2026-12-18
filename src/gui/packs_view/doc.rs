//! The pixel document behind the texture editor: frames, undo history and drawing operations.
//!
//! Nothing here touches the UI, so it can be tested on its own.

pub type Px = [u8; 4];

pub const CLEAR: Px = [0, 0, 0, 0];

/// Undo history is trimmed to about this many bytes of pixels.
const UNDO_BUDGET: usize = 96 * 1024 * 1024;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tool {
    Pencil,
    Eraser,
    Fill,
    Picker,
    Line,
    Rect,
    /// Select a box of pixels, then move or turn them.
    Select,
    Hand,
}

/// One undo step: either a single frame, or the whole texture (size, frames, selected frame).
enum Snap {
    Frame(usize, Vec<u8>),
    /// width, height, frames, selected frame, and how long each frame lasts
    All(usize, usize, Vec<Vec<u8>>, usize, Vec<u32>),
}

impl Snap {
    fn bytes(&self) -> usize {
        match self {
            Snap::Frame(_, p) => p.len(),
            Snap::All(_, _, f, _, _) => f.iter().map(|x| x.len()).sum(),
        }
    }
}

/* ---------------------------------------------------------------------- */
/* Selections                                                               */
/* ---------------------------------------------------------------------- */

/// A box of pixels. Once it is moved or turned it is "lifted": the pixels are cut out of the
/// frame and drawn back every time from the untouched original, so turning never blurs them.
struct Sel {
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    frame: usize,
    lift: Option<Lift>,
}

struct Lift {
    /// The selected pixels as they were cut out (w * h * 4 bytes).
    src: Vec<u8>,
    /// The frame with the hole left behind.
    base: Vec<u8>,
    /// Where the middle of the pixels is, in picture coordinates.
    cx: f32,
    cy: f32,
    /// Clockwise, in degrees.
    angle: f32,
}

/// Where a selection is, for drawing it and for hit tests. Coordinates are in picture pixels.
#[derive(Clone, Copy, Debug)]
pub struct SelGeom {
    pub cx: f32,
    pub cy: f32,
    /// Half the width and height of the box before it is turned.
    pub hw: f32,
    pub hh: f32,
    pub angle: f32,
}

impl SelGeom {
    /// The four corners: top left, top right, bottom right, bottom left (after turning).
    pub fn corners(&self) -> [(f32, f32); 4] {
        let (cs, sn) = sincos(self.angle);
        let at = |x: f32, y: f32| (self.cx + x * cs - y * sn, self.cy + x * sn + y * cs);
        [at(-self.hw, -self.hh), at(self.hw, -self.hh), at(self.hw, self.hh), at(-self.hw, self.hh)]
    }

    /// The direction the top of the box points in (a unit vector).
    pub fn up(&self) -> (f32, f32) {
        let (cs, sn) = sincos(self.angle);
        (sn, -cs)
    }

    /// Is this point (in picture coordinates) inside the turned box?
    pub fn contains(&self, x: f32, y: f32) -> bool {
        let (cs, sn) = sincos(self.angle);
        let (px, py) = (x - self.cx, y - self.cy);
        let u = px * cs + py * sn;
        let v = -px * sn + py * cs;
        u.abs() <= self.hw && v.abs() <= self.hh
    }
}

/// (cos, sin) of an angle in degrees, exact for quarter turns so those never lose a pixel.
fn sincos(deg: f32) -> (f32, f32) {
    let q = deg / 90.0;
    if (q - q.round()).abs() < 1e-3 {
        match (q.round() as i32).rem_euclid(4) {
            0 => (1.0, 0.0),
            1 => (0.0, 1.0),
            2 => (-1.0, 0.0),
            _ => (0.0, -1.0),
        }
    } else {
        let r = deg.to_radians();
        (r.cos(), r.sin())
    }
}

/// Keep an angle in (-180, 180].
fn norm_angle(deg: f32) -> f32 {
    let mut a = deg % 360.0;
    if a > 180.0 {
        a -= 360.0;
    }
    if a <= -180.0 {
        a += 360.0;
    }
    a
}

/// The middle of a lifted box. At quarter turns it is nudged by at most half a pixel so that
/// the turned box lands exactly on the pixel grid.
fn eff_center(w: i32, h: i32, cx: f32, cy: f32, angle: f32) -> (f32, f32) {
    let q = angle / 90.0;
    if (q - q.round()).abs() < 1e-3 {
        let odd = (q.round() as i32).rem_euclid(2) == 1;
        let (dw, dh) = if odd { (h, w) } else { (w, h) };
        let fx = (dw % 2) as f32 * 0.5;
        let fy = (dh % 2) as f32 * 0.5;
        ((cx - fx).round() + fx, (cy - fy).round() + fy)
    } else {
        (cx, cy)
    }
}

/// Lay one pixel over another (normal alpha blending).
fn over(dst: &mut [u8], s: [u8; 4]) {
    match s[3] {
        0 => {}
        255 => dst.copy_from_slice(&s),
        a => {
            let sa = a as f32 / 255.0;
            let da = dst[3] as f32 / 255.0;
            let oa = sa + da * (1.0 - sa);
            for k in 0..3 {
                dst[k] = ((s[k] as f32 * sa + dst[k] as f32 * da * (1.0 - sa)) / oa).round().clamp(0.0, 255.0) as u8;
            }
            dst[3] = (oa * 255.0).round().clamp(0.0, 255.0) as u8;
        }
    }
}

pub struct Doc {
    /// Size of one frame.
    pub w: usize,
    pub h: usize,
    /// RGBA pixels of every frame; one entry for a normal texture.
    pub frames: Vec<Vec<u8>>,
    pub cur: usize,
    pub changed: bool,
    /// Brush edge length in pixels.
    pub brush: usize,
    pub mirror_x: bool,
    pub mirror_y: bool,
    /// Animation speed in game ticks per frame, and whether frames blend into each other.
    pub frametime: u32,
    pub interpolate: bool,
    /// How long each frame lasts in ticks; 0 means the texture's `frametime`.
    pub times: Vec<u32>,
    /// Bumped whenever a frame's pixels change, so pictures know when to refresh.
    pub rev: Vec<u64>,
    orig: (usize, usize, Vec<Vec<u8>>, Vec<u32>),
    undo: Vec<Snap>,
    redo: Vec<Snap>,
    clock: u64,
    sel: Option<Sel>,
}

impl Doc {
    pub fn new(w: usize, h: usize, frames: Vec<Vec<u8>>, frametime: u32, interpolate: bool) -> Doc {
        let n = frames.len();
        Doc {
            w,
            h,
            orig: (w, h, frames.clone(), vec![0; n]),
            times: vec![0; n],
            frames,
            cur: 0,
            changed: false,
            brush: 1,
            mirror_x: false,
            mirror_y: false,
            frametime: frametime.max(1),
            interpolate,
            rev: vec![1; n],
            undo: Vec::new(),
            redo: Vec::new(),
            clock: 1,
            sel: None,
        }
    }

    /// Give each frame its own length (ignored unless there is one entry per frame).
    pub fn with_times(mut self, times: Vec<u32>) -> Doc {
        if times.len() == self.frames.len() {
            self.orig.3 = times.clone();
            self.times = times;
        }
        self
    }

    /// How many ticks frame `i` lasts.
    pub fn ticks(&self, i: usize) -> u32 {
        match self.times.get(i) {
            Some(t) if *t > 0 => *t,
            _ => self.frametime.max(1),
        }
    }

    /// The frame showing `secs` seconds into the loop, the one after it, and how far (0 to 1)
    /// it is from one to the other. Each frame lasts its own number of ticks (20 a second).
    pub fn frame_at(&self, secs: f64) -> (usize, usize, f32) {
        let n = self.frames.len().max(1);
        let total: u32 = (0..n).map(|i| self.ticks(i)).sum();
        let mut t = (secs * 20.0).rem_euclid(total.max(1) as f64);
        for i in 0..n {
            let len = self.ticks(i) as f64;
            if t < len {
                return (i, (i + 1) % n, (t / len) as f32);
            }
            t -= len;
        }
        (0, 0, 0.0)
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    pub fn is_animated(&self) -> bool {
        self.frames.len() > 1
    }

    /// Treat the current state as the starting point: no history, nothing unsaved.
    pub fn rebase(&mut self) {
        self.orig = (self.w, self.h, self.frames.clone(), self.times.clone());
        self.undo.clear();
        self.redo.clear();
        self.changed = false;
    }

    pub fn mark_saved(&mut self) {
        self.changed = false;
    }

    /// All frames stacked top to bottom, the way Minecraft stores an animated texture.
    pub fn strip(&self) -> Vec<u8> {
        self.frames.concat()
    }

    pub fn strip_height(&self) -> usize {
        self.h * self.frames.len()
    }

    /// What to save in the `.mcmeta`, or None for a still texture.
    pub fn anim_params(&self) -> Option<crate::packs::AnimSave> {
        self.is_animated().then(|| crate::packs::AnimSave {
            frametime: self.frametime,
            interpolate: self.interpolate,
            frame_w: self.w as u32,
            frame_h: self.h as u32,
            times: self.times.clone(),
        })
    }

    /* ---------------- change tracking ---------------- */

    /// The current frame's pixels changed.
    pub fn touch(&mut self) {
        self.changed = true;
        self.clock += 1;
        let c = self.clock;
        if let Some(r) = self.rev.get_mut(self.cur) {
            *r = c;
        }
    }

    /// Frames were added, removed or resized: every picture must be rebuilt.
    fn relayout(&mut self) {
        self.changed = true;
        self.clock += 1;
        self.rev = vec![self.clock; self.frames.len()];
    }

    /* ---------------- undo ---------------- */

    fn push_undo(&mut self, s: Snap) {
        self.undo.push(s);
        self.redo.clear();
        let mut total: usize = self.undo.iter().map(|s| s.bytes()).sum();
        while total > UNDO_BUDGET && self.undo.len() > 1 {
            total -= self.undo.remove(0).bytes();
        }
    }

    /// Remember the current frame before changing it.
    pub fn snapshot(&mut self) {
        // the selection's pixels are already part of the frame: drop the selection, keep them
        self.sel = None;
        let s = Snap::Frame(self.cur, self.frames[self.cur].clone());
        self.push_undo(s);
    }

    /// Remember everything before a change that touches several frames or the size.
    pub fn snapshot_all(&mut self) {
        self.sel = None;
        let s = Snap::All(self.w, self.h, self.frames.clone(), self.cur, self.times.clone());
        self.push_undo(s);
    }

    /// Put a snapshot in place and return what it replaced.
    fn swap_in(&mut self, s: Snap) -> Snap {
        match s {
            Snap::Frame(i, p) => {
                let i = i.min(self.frames.len() - 1);
                let old = std::mem::replace(&mut self.frames[i], p);
                self.cur = i;
                self.touch();
                Snap::Frame(i, old)
            }
            Snap::All(w, h, f, c, t) => {
                let old = Snap::All(self.w, self.h, std::mem::replace(&mut self.frames, f), self.cur, std::mem::replace(&mut self.times, t));
                self.w = w;
                self.h = h;
                self.cur = c.min(self.frames.len() - 1);
                self.relayout();
                old
            }
        }
    }

    pub fn undo_step(&mut self) {
        self.sel = None;
        if let Some(s) = self.undo.pop() {
            let inv = self.swap_in(s);
            self.redo.push(inv);
        }
    }

    pub fn redo_step(&mut self) {
        self.sel = None;
        if let Some(s) = self.redo.pop() {
            let inv = self.swap_in(s);
            self.undo.push(inv);
        }
    }

    /* ---------------- pixels ---------------- */

    pub fn inside(&self, x: i32, y: i32) -> bool {
        x >= 0 && y >= 0 && (x as usize) < self.w && (y as usize) < self.h
    }

    /// The colour at a pixel of the current frame (clear outside the picture).
    pub fn px(&self, x: i32, y: i32) -> Px {
        if !self.inside(x, y) {
            return CLEAR;
        }
        let o = (y as usize * self.w + x as usize) * 4;
        let p = &self.frames[self.cur];
        [p[o], p[o + 1], p[o + 2], p[o + 3]]
    }

    /// Write one pixel of the current frame (ignored outside the picture). No mirroring.
    fn set(&mut self, x: i32, y: i32, c: Px) {
        if !self.inside(x, y) {
            return;
        }
        let o = (y as usize * self.w + x as usize) * 4;
        let cur = self.cur;
        self.frames[cur][o..o + 4].copy_from_slice(&c);
    }

    /// Write one pixel and its mirror images.
    fn put(&mut self, x: i32, y: i32, c: Px) {
        let (mx, my) = (self.w as i32 - 1 - x, self.h as i32 - 1 - y);
        self.set(x, y, c);
        if self.mirror_x {
            self.set(mx, y, c);
        }
        if self.mirror_y {
            self.set(x, my, c);
        }
        if self.mirror_x && self.mirror_y {
            self.set(mx, my, c);
        }
    }

    /// The pixels a brush centred on (x, y) covers, as a clamped (x0, y0, x1, y1) box (inclusive).
    pub fn brush_box(&self, x: i32, y: i32) -> (i32, i32, i32, i32) {
        let b = self.brush.max(1) as i32;
        let x0 = x - (b - 1) / 2;
        let y0 = y - (b - 1) / 2;
        (x0, y0, x0 + b - 1, y0 + b - 1)
    }

    /// Paint a brush-sized square centred on (x, y).
    pub fn stamp(&mut self, x: i32, y: i32, c: Px) {
        let (x0, y0, x1, y1) = self.brush_box(x, y);
        for py in y0..=y1 {
            for px in x0..=x1 {
                self.put(px, py, c);
            }
        }
    }

    /// Paint a stroke: a line of stamps from the last point (if any) to the new one.
    pub fn stroke(&mut self, from: Option<(i32, i32)>, to: (i32, i32), c: Px) {
        let (fx, fy) = from.unwrap_or(to);
        for (x, y) in line_points(fx, fy, to.0, to.1) {
            self.stamp(x, y, c);
        }
        self.touch();
    }

    /// Stamp every point (a line or box outline worked out by `line_points` / `rect_points`).
    pub fn stamp_all(&mut self, pts: &[(i32, i32)], c: Px) {
        for &(x, y) in pts {
            self.stamp(x, y, c);
        }
        self.touch();
    }

    /// Fill the connected area of one colour. Does nothing outside the picture.
    pub fn flood(&mut self, x: i32, y: i32, c: Px) {
        if !self.inside(x, y) {
            return;
        }
        let target = self.px(x, y);
        if target == c {
            return;
        }
        let mut stack = vec![(x, y)];
        while let Some((cx, cy)) = stack.pop() {
            if !self.inside(cx, cy) || self.px(cx, cy) != target {
                continue;
            }
            self.set(cx, cy, c);
            stack.extend([(cx + 1, cy), (cx - 1, cy), (cx, cy + 1), (cx, cy - 1)]);
        }
        self.touch();
    }

    /* ---------------- whole-frame edits (each one is an undo step) ---------------- */

    pub fn flip(&mut self, horizontal: bool) {
        self.snapshot();
        let (w, h, cur) = (self.w, self.h, self.cur);
        let p = &mut self.frames[cur];
        let (xs, ys) = if horizontal { (w / 2, h) } else { (w, h / 2) };
        for y in 0..ys {
            for x in 0..xs {
                let (bx, by) = if horizontal { (w - 1 - x, y) } else { (x, h - 1 - y) };
                for k in 0..4 {
                    p.swap((y * w + x) * 4 + k, (by * w + bx) * 4 + k);
                }
            }
        }
        self.touch();
    }

    pub fn can_rotate(&self) -> bool {
        self.w == self.h
    }

    /// Turn the current frame a quarter turn clockwise (square textures only).
    pub fn rotate(&mut self) {
        if !self.can_rotate() {
            return;
        }
        self.snapshot();
        let (n, cur) = (self.w, self.cur);
        let src = self.frames[cur].clone();
        for y in 0..n {
            for x in 0..n {
                let s = (y * n + x) * 4;
                let d = (x * n + (n - 1 - y)) * 4;
                self.frames[cur][d..d + 4].copy_from_slice(&src[s..s + 4]);
            }
        }
        self.touch();
    }

    /// Multiply the brightness of the current frame.
    pub fn shade(&mut self, f: f32) {
        self.snapshot();
        let cur = self.cur;
        for p in self.frames[cur].chunks_exact_mut(4) {
            for c in p.iter_mut().take(3) {
                *c = (*c as f32 * f).round().clamp(0.0, 255.0) as u8;
            }
        }
        self.touch();
    }

    /// Make the current frame completely see-through.
    pub fn clear_frame(&mut self) {
        self.snapshot();
        let cur = self.cur;
        self.frames[cur].iter_mut().for_each(|b| *b = 0);
        self.touch();
    }

    /// Scale every frame to be `nw` pixels wide, keeping the shape. Growing keeps hard pixel edges.
    pub fn resize(&mut self, nw: usize) {
        if nw == 0 || nw == self.w {
            return;
        }
        self.snapshot_all();
        let (ow, oh) = (self.w, self.h);
        let nh = (oh * nw / ow).max(1);
        for f in self.frames.iter_mut() {
            *f = scale(f, ow, oh, nw, nh);
        }
        self.w = nw;
        self.h = nh;
        self.relayout();
    }

    /// Replace everything with one picture.
    pub fn replace_with(&mut self, w: usize, h: usize, pix: Vec<u8>) {
        self.snapshot_all();
        self.w = w;
        self.h = h;
        self.frames = vec![pix];
        self.times = vec![0];
        self.cur = 0;
        self.relayout();
    }

    /// Go back to how the texture was when it was opened.
    pub fn start_over(&mut self) {
        self.snapshot_all();
        self.w = self.orig.0;
        self.h = self.orig.1;
        self.frames = self.orig.2.clone();
        self.times = self.orig.3.clone();
        self.cur = 0;
        self.relayout();
    }

    /* ---------------- selection: move and turn pixels ---------------- */

    pub fn has_selection(&self) -> bool {
        self.sel.is_some()
    }

    /// The frame the selection belongs to.
    pub fn sel_frame(&self) -> Option<usize> {
        self.sel.as_ref().map(|s| s.frame)
    }

    pub fn sel_geom(&self) -> Option<SelGeom> {
        let s = self.sel.as_ref()?;
        let (hw, hh) = (s.w as f32 / 2.0, s.h as f32 / 2.0);
        Some(match &s.lift {
            Some(l) => {
                let (cx, cy) = eff_center(s.w, s.h, l.cx, l.cy, l.angle);
                SelGeom { cx, cy, hw, hh, angle: l.angle }
            }
            None => SelGeom { cx: s.x as f32 + hw, cy: s.y as f32 + hh, hw, hh, angle: 0.0 },
        })
    }

    /// Current turn of the selection in degrees (clockwise).
    pub fn sel_angle(&self) -> f32 {
        self.sel.as_ref().and_then(|s| s.lift.as_ref()).map_or(0.0, |l| l.angle)
    }

    /// Select the box with opposite corners `a` and `b` (clamped to the picture).
    pub fn select_rect(&mut self, a: (i32, i32), b: (i32, i32)) {
        self.sel = None;
        let (mw, mh) = (self.w as i32 - 1, self.h as i32 - 1);
        let (x0, x1) = (a.0.min(b.0).clamp(0, mw), a.0.max(b.0).clamp(0, mw));
        let (y0, y1) = (a.1.min(b.1).clamp(0, mh), a.1.max(b.1).clamp(0, mh));
        self.sel = Some(Sel { x: x0, y: y0, w: x1 - x0 + 1, h: y1 - y0 + 1, frame: self.cur, lift: None });
    }

    pub fn select_all(&mut self) {
        self.select_rect((0, 0), (self.w as i32 - 1, self.h as i32 - 1));
    }

    /// Put the pixels down where they are and drop the selection.
    pub fn deselect(&mut self) {
        self.sel = None;
    }

    /// Cut the selected pixels out of the frame so they can be moved. One undo step.
    fn lift(&mut self) {
        let cur = self.cur;
        let (sx, sy, sw, sh) = match self.sel.as_ref() {
            Some(s) if s.lift.is_none() => (s.x, s.y, s.w, s.h),
            _ => return,
        };
        let w = self.w as i32;
        let before = self.frames[cur].clone();
        let mut base = before.clone();
        let mut src = vec![0u8; (sw * sh * 4) as usize];
        for y in 0..sh {
            for x in 0..sw {
                let o = (((sy + y) * w + sx + x) * 4) as usize;
                let d = ((y * sw + x) * 4) as usize;
                src[d..d + 4].copy_from_slice(&base[o..o + 4]);
                base[o..o + 4].fill(0);
            }
        }
        self.push_undo(Snap::Frame(cur, before));
        if let Some(s) = self.sel.as_mut() {
            s.lift = Some(Lift { src, base, cx: sx as f32 + sw as f32 / 2.0, cy: sy as f32 + sh as f32 / 2.0, angle: 0.0 });
        }
    }

    /// The lifted pixels laid over `base` at their current place and turn.
    fn compose(&self, base: &[u8]) -> Option<Vec<u8>> {
        let (dw, dh) = (self.w as i32, self.h as i32);
        let sel = self.sel.as_ref()?;
        let l = sel.lift.as_ref()?;
        let (sw, sh) = (sel.w, sel.h);
        let (cx, cy) = eff_center(sw, sh, l.cx, l.cy, l.angle);
        let (cs, sn) = sincos(l.angle);
        let ex = (sw as f32 * cs.abs() + sh as f32 * sn.abs()) / 2.0;
        let ey = (sw as f32 * sn.abs() + sh as f32 * cs.abs()) / 2.0;
        let x0 = ((cx - ex).floor() as i32).max(0);
        let x1 = ((cx + ex).ceil() as i32).min(dw - 1);
        let y0 = ((cy - ey).floor() as i32).max(0);
        let y1 = ((cy + ey).ceil() as i32).min(dh - 1);
        let mut out = base.to_vec();
        for y in y0..=y1 {
            for x in x0..=x1 {
                // which pixel of the original lands here? (turn the other way)
                let px = x as f32 + 0.5 - cx;
                let py = y as f32 + 0.5 - cy;
                let u = px * cs + py * sn + sw as f32 / 2.0;
                let v = -px * sn + py * cs + sh as f32 / 2.0;
                let (ix, iy) = (u.floor() as i32, v.floor() as i32);
                if ix < 0 || iy < 0 || ix >= sw || iy >= sh {
                    continue;
                }
                let s = ((iy * sw + ix) * 4) as usize;
                let o = ((y * dw + x) * 4) as usize;
                over(&mut out[o..o + 4], [l.src[s], l.src[s + 1], l.src[s + 2], l.src[s + 3]]);
            }
        }
        Some(out)
    }

    /// Draw the lifted pixels onto the hole-punched frame at their current place and turn.
    fn render_lift(&mut self) {
        let cur = self.cur;
        let out = match self.sel.as_ref().and_then(|s| s.lift.as_ref()) {
            Some(l) => self.compose(&l.base),
            None => None,
        };
        if let Some(out) = out {
            self.frames[cur] = out;
            self.touch();
        }
    }

    /// Move the selected pixels by whole pixels.
    pub fn sel_move(&mut self, dx: i32, dy: i32) {
        if self.sel.is_none() || (dx == 0 && dy == 0) {
            return;
        }
        self.lift();
        if let Some(l) = self.sel.as_mut().and_then(|s| s.lift.as_mut()) {
            l.cx += dx as f32;
            l.cy += dy as f32;
        }
        self.render_lift();
    }

    /// Turn the selected pixels to this angle (degrees, clockwise).
    pub fn sel_set_angle(&mut self, deg: f32) {
        if self.sel.is_none() {
            return;
        }
        self.lift();
        if let Some(l) = self.sel.as_mut().and_then(|s| s.lift.as_mut()) {
            l.angle = norm_angle(deg);
        }
        self.render_lift();
    }

    /// Turn the selected pixels a bit further.
    pub fn sel_turn(&mut self, deg: f32) {
        let a = self.sel_angle() + deg;
        self.sel_set_angle(a);
    }

    /// Mirror the selected pixels inside their own box.
    pub fn sel_flip(&mut self, horizontal: bool) {
        if self.sel.is_none() {
            return;
        }
        self.lift();
        if let Some(s) = self.sel.as_mut() {
            let (sw, sh) = (s.w as usize, s.h as usize);
            if let Some(l) = s.lift.as_mut() {
                let mut out = l.src.clone();
                for y in 0..sh {
                    for x in 0..sw {
                        let (bx, by) = if horizontal { (sw - 1 - x, y) } else { (x, sh - 1 - y) };
                        let (a, b) = ((y * sw + x) * 4, (by * sw + bx) * 4);
                        out[b..b + 4].copy_from_slice(&l.src[a..a + 4]);
                    }
                }
                l.src = out;
                // a mirrored, turned picture is the same as turning the other way
                l.angle = norm_angle(-l.angle);
            }
        }
        self.render_lift();
    }

    /// Remove the selected pixels and drop the selection.
    pub fn sel_delete(&mut self) {
        self.lift();
        let cur = self.cur;
        if let Some(s) = self.sel.take() {
            if let Some(l) = s.lift {
                self.frames[cur] = l.base;
                self.touch();
            }
        }
    }

    /* ---------------- copy and paste ---------------- */

    /// The selected pixels as they look now (turned too), cropped to the box they fill.
    fn sel_pixels(&self) -> Option<(usize, usize, Vec<u8>)> {
        let s = self.sel.as_ref()?;
        let (dw, dh) = (self.w as i32, self.h as i32);
        let (frame, x0, y0, x1, y1): (Vec<u8>, i32, i32, i32, i32) = match &s.lift {
            None => (self.frames[self.cur].clone(), s.x, s.y, s.x + s.w - 1, s.y + s.h - 1),
            Some(_) => {
                let g = self.sel_geom()?;
                let cs = g.corners();
                let lo = |f: fn(&(f32, f32)) -> f32| cs.iter().map(f).fold(f32::MAX, f32::min);
                let hi = |f: fn(&(f32, f32)) -> f32| cs.iter().map(f).fold(f32::MIN, f32::max);
                let blank = vec![0u8; self.frames[self.cur].len()];
                (
                    self.compose(&blank)?,
                    lo(|p| p.0).floor() as i32,
                    lo(|p| p.1).floor() as i32,
                    hi(|p| p.0).ceil() as i32 - 1,
                    hi(|p| p.1).ceil() as i32 - 1,
                )
            }
        };
        let (x0, y0, x1, y1) = (x0.max(0), y0.max(0), x1.min(dw - 1), y1.min(dh - 1));
        if x1 < x0 || y1 < y0 {
            return None;
        }
        let (w, h) = ((x1 - x0 + 1) as usize, (y1 - y0 + 1) as usize);
        let mut out = Vec::with_capacity(w * h * 4);
        for y in y0..=y1 {
            let o = ((y * dw + x0) * 4) as usize;
            out.extend_from_slice(&frame[o..o + w * 4]);
        }
        Some((w, h, out))
    }

    /// What Copy takes: the selection, or the whole current frame when nothing is selected.
    /// The last value says whether it is the whole frame.
    pub fn copy_source(&self) -> Option<(usize, usize, Vec<u8>, bool)> {
        if self.sel.is_some() {
            return self.sel_pixels().map(|(w, h, p)| (w, h, p, false));
        }
        Some((self.w, self.h, self.frames[self.cur].clone(), true))
    }

    /// Put a picture on the current frame as a floating selection that can still be moved and
    /// turned. `replace` throws away what was there (pasting a whole texture). One undo step.
    pub fn paste(&mut self, w: usize, h: usize, pix: Vec<u8>, replace: bool) {
        if w == 0 || h == 0 || pix.len() != w * h * 4 {
            return;
        }
        let cur = self.cur;
        let before = self.frames[cur].clone();
        self.sel = None;
        self.push_undo(Snap::Frame(cur, before.clone()));
        let base = if replace { vec![0u8; before.len()] } else { before };
        let (w, h) = (w as i32, h as i32);
        let x = ((self.w as i32 - w) / 2).max(0);
        let y = ((self.h as i32 - h) / 2).max(0);
        self.sel = Some(Sel {
            x,
            y,
            w,
            h,
            frame: cur,
            lift: Some(Lift { src: pix, base, cx: x as f32 + w as f32 / 2.0, cy: y as f32 + h as f32 / 2.0, angle: 0.0 }),
        });
        self.render_lift();
    }

    /* ---------------- animation frames ---------------- */

    /// Insert a copy of the current frame after it and select the copy.
    pub fn add_frame(&mut self) {
        self.snapshot_all();
        let copy = self.frames[self.cur].clone();
        let t = self.times.get(self.cur).copied().unwrap_or(0);
        self.frames.insert(self.cur + 1, copy);
        self.times.insert(self.cur + 1, t);
        self.cur += 1;
        self.relayout();
    }

    pub fn delete_frame(&mut self) {
        if self.frames.len() < 2 {
            return;
        }
        self.snapshot_all();
        self.frames.remove(self.cur);
        if self.cur < self.times.len() {
            self.times.remove(self.cur);
        }
        self.cur = self.cur.min(self.frames.len() - 1);
        self.relayout();
    }

    pub fn move_frame(&mut self, dir: i32) {
        let to = self.cur as i32 + dir;
        if to < 0 || to as usize >= self.frames.len() {
            return;
        }
        self.snapshot_all();
        self.frames.swap(self.cur, to as usize);
        self.times.swap(self.cur, to as usize);
        self.cur = to as usize;
        self.relayout();
    }

    /// The most used opaque colours of the first frame: a handy starting palette.
    pub fn palette(&self, max: usize) -> Vec<Px> {
        let mut counts: std::collections::HashMap<Px, usize> = std::collections::HashMap::new();
        for p in self.frames[0].chunks_exact(4) {
            if p[3] > 0 {
                *counts.entry([p[0], p[1], p[2], p[3]]).or_insert(0) += 1;
            }
        }
        let mut cs: Vec<(Px, usize)> = counts.into_iter().collect();
        cs.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
        cs.into_iter().take(max).map(|(c, _)| c).collect()
    }
}

/* ---------------------------------------------------------------------- */
/* Shapes                                                                   */
/* ---------------------------------------------------------------------- */

/// Pixels on the straight line between two points (both included).
pub fn line_points(x0: i32, y0: i32, x1: i32, y1: i32) -> Vec<(i32, i32)> {
    let mut pts = Vec::new();
    let (mut x, mut y) = (x0, y0);
    let dx = (x1 - x0).abs();
    let dy = -(y1 - y0).abs();
    let sx = if x0 < x1 { 1 } else { -1 };
    let sy = if y0 < y1 { 1 } else { -1 };
    let mut err = dx + dy;
    loop {
        pts.push((x, y));
        if x == x1 && y == y1 {
            break;
        }
        let e2 = 2 * err;
        if e2 >= dy {
            err += dy;
            x += sx;
        }
        if e2 <= dx {
            err += dx;
            y += sy;
        }
    }
    pts
}

/// Pixels of the box with opposite corners `a` and `b`: its outline, or all of it when `filled`.
pub fn rect_points(a: (i32, i32), b: (i32, i32), filled: bool) -> Vec<(i32, i32)> {
    let (x0, x1) = (a.0.min(b.0), a.0.max(b.0));
    let (y0, y1) = (a.1.min(b.1), a.1.max(b.1));
    let mut pts = Vec::new();
    for y in y0..=y1 {
        for x in x0..=x1 {
            if filled || x == x0 || x == x1 || y == y0 || y == y1 {
                pts.push((x, y));
            }
        }
    }
    pts
}

/// The pixels a Line or Rect drag from `a` to `b` covers.
pub fn shape_points(tool: Tool, a: (i32, i32), b: (i32, i32), filled: bool) -> Vec<(i32, i32)> {
    match tool {
        Tool::Line => line_points(a.0, a.1, b.0, b.1),
        Tool::Rect => rect_points(a, b, filled),
        _ => Vec::new(),
    }
}

/* ---------------------------------------------------------------------- */
/* Resizing                                                                 */
/* ---------------------------------------------------------------------- */

/// Resample an RGBA picture. Growing repeats pixels (sharp edges); shrinking averages the
/// pixels that merge, weighting by opacity so see-through areas do not darken the colours.
pub fn scale(src: &[u8], ow: usize, oh: usize, nw: usize, nh: usize) -> Vec<u8> {
    let mut out = vec![0u8; nw * nh * 4];
    for ny in 0..nh {
        let y0 = ny * oh / nh;
        let y1 = (((ny + 1) * oh + nh - 1) / nh).max(y0 + 1).min(oh);
        for nx in 0..nw {
            let x0 = nx * ow / nw;
            let x1 = (((nx + 1) * ow + nw - 1) / nw).max(x0 + 1).min(ow);
            let (mut r, mut g, mut b, mut a, mut n) = (0u64, 0u64, 0u64, 0u64, 0u64);
            for sy in y0..y1 {
                for sx in x0..x1 {
                    let o = (sy * ow + sx) * 4;
                    let al = src[o + 3] as u64;
                    r += src[o] as u64 * al;
                    g += src[o + 1] as u64 * al;
                    b += src[o + 2] as u64 * al;
                    a += al;
                    n += 1;
                }
            }
            let d = (ny * nw + nx) * 4;
            if a > 0 {
                out[d] = (r / a) as u8;
                out[d + 1] = (g / a) as u8;
                out[d + 2] = (b / a) as u8;
            }
            out[d + 3] = (a / n.max(1)) as u8;
        }
    }
    out
}

/// A tall picture made of square frames is an animation: cut it into frames, in the order given
/// (empty means top to bottom). None when the picture is not a stack of squares.
#[cfg(test)]
pub fn split_strip(w: usize, h: usize, pix: &[u8], order: &[usize]) -> Option<Vec<Vec<u8>>> {
    split_frames(w, h, w, pix, order, &[]).map(|(f, _)| f)
}

/// Cut a picture `w` wide and `h` tall into frames that are `fh` tall (the texture's own frame
/// height; the frames are as wide as the picture). `order` lists which frame to show next (empty:
/// top to bottom) and `times` how long each of those lasts; the lengths come back lined up with
/// the frames that were kept.
pub fn split_frames(w: usize, h: usize, fh: usize, pix: &[u8], order: &[usize], times: &[u32]) -> Option<(Vec<Vec<u8>>, Vec<u32>)> {
    if w == 0 || fh == 0 || h <= fh || h % fh != 0 || pix.len() < w * h * 4 {
        return None;
    }
    let strips: Vec<&[u8]> = pix.chunks(w * fh * 4).collect();
    let (frames, lens): (Vec<Vec<u8>>, Vec<u32>) = if order.is_empty() {
        (strips.iter().map(|s| s.to_vec()).collect(), vec![0; strips.len()])
    } else {
        let mut f = Vec::new();
        let mut t = Vec::new();
        for (k, &i) in order.iter().enumerate() {
            if i < strips.len() {
                f.push(strips[i].to_vec());
                t.push(times.get(k).copied().unwrap_or(0));
            }
        }
        (f, t)
    };
    (!frames.is_empty()).then_some((frames, lens))
}

#[cfg(test)]
mod tests {
    use super::*;

    const RED: Px = [255, 0, 0, 255];
    const BLUE: Px = [0, 0, 255, 255];

    fn blank(w: usize, h: usize) -> Doc {
        Doc::new(w, h, vec![vec![0; w * h * 4]], 2, false)
    }

    #[test]
    fn line_and_rect_shapes() {
        assert_eq!(line_points(0, 0, 3, 0), vec![(0, 0), (1, 0), (2, 0), (3, 0)]);
        assert_eq!(line_points(2, 2, 2, 2), vec![(2, 2)]);
        let diag = line_points(0, 0, 3, 3);
        assert_eq!(diag, vec![(0, 0), (1, 1), (2, 2), (3, 3)]);
        assert_eq!(rect_points((1, 1), (3, 3), true).len(), 9);
        assert_eq!(rect_points((3, 3), (1, 1), false).len(), 8);
        assert!(!rect_points((1, 1), (3, 3), false).contains(&(2, 2)));
        assert_eq!(shape_points(Tool::Pencil, (0, 0), (5, 5), false).len(), 0);
    }

    #[test]
    fn brush_and_mirror() {
        let mut d = blank(8, 8);
        d.stamp(1, 1, RED);
        assert_eq!(d.px(1, 1), RED);
        assert_eq!(d.px(6, 1), CLEAR);
        d.mirror_x = true;
        d.stamp(1, 2, RED);
        assert_eq!(d.px(6, 2), RED);
        d.mirror_y = true;
        d.stamp(0, 0, BLUE);
        assert_eq!((d.px(7, 0), d.px(0, 7), d.px(7, 7)), (BLUE, BLUE, BLUE));
        // 3x3 brush covers the neighbours, and drawing off the edge is safe
        let mut e = blank(4, 4);
        e.brush = 3;
        e.stamp(0, 0, RED);
        assert_eq!((e.px(0, 0), e.px(1, 1), e.px(2, 2)), (RED, RED, CLEAR));
        e.stamp(-5, 40, RED);
        // an even brush stays on the pixel it was clicked on
        let mut f = blank(6, 6);
        f.brush = 2;
        assert_eq!(f.brush_box(3, 3), (3, 3, 4, 4));
    }

    #[test]
    fn stroke_connects_points() {
        let mut d = blank(8, 8);
        d.snapshot();
        d.stroke(None, (0, 0), RED);
        d.stroke(Some((0, 0)), (7, 0), RED);
        assert!((0..8).all(|x| d.px(x, 0) == RED));
        assert!(d.changed);
    }

    #[test]
    fn flood_fills_only_connected_area() {
        let mut d = blank(4, 4);
        d.stamp(2, 0, BLUE);
        d.stamp(2, 1, BLUE);
        d.stamp(2, 2, BLUE);
        d.stamp(2, 3, BLUE);
        d.flood(0, 0, RED);
        assert_eq!(d.px(1, 3), RED);
        assert_eq!(d.px(3, 0), CLEAR);
        d.flood(-1, 0, RED); // outside: ignored
        d.flood(0, 0, RED); // already that colour: ignored
    }

    #[test]
    fn undo_and_redo_restore_pixels_and_layout() {
        let mut d = blank(4, 4);
        d.snapshot();
        d.stamp(1, 1, RED);
        d.touch();
        d.undo_step();
        assert_eq!(d.px(1, 1), CLEAR);
        d.redo_step();
        assert_eq!(d.px(1, 1), RED);
        d.resize(8);
        assert_eq!((d.w, d.h), (8, 8));
        d.undo_step();
        assert_eq!((d.w, d.h), (4, 4));
        assert_eq!(d.px(1, 1), RED);
        assert!(d.can_redo());
        d.snapshot();
        assert!(!d.can_redo());
    }

    #[test]
    fn flip_and_rotate() {
        let mut d = blank(2, 2);
        d.stamp(0, 0, RED);
        d.flip(true);
        assert_eq!(d.px(1, 0), RED);
        d.flip(false);
        assert_eq!(d.px(1, 1), RED);
        d.rotate(); // bottom-right goes to bottom-left
        assert_eq!(d.px(0, 1), RED);
        let mut e = blank(3, 3);
        e.stamp(0, 0, RED); // top-left goes to top-right
        e.rotate();
        assert_eq!(e.px(2, 0), RED);
        let mut r = blank(4, 2);
        assert!(!r.can_rotate());
        r.rotate();
        assert_eq!((r.w, r.h), (4, 2));
    }

    #[test]
    fn resize_up_and_down_keep_the_picture() {
        let mut d = blank(2, 2);
        d.stamp(0, 0, RED);
        d.resize(4);
        assert_eq!((d.px(0, 0), d.px(1, 1), d.px(2, 2)), (RED, RED, CLEAR));
        d.resize(2);
        assert_eq!(d.px(0, 0), RED);
        assert_eq!(d.px(1, 1), CLEAR);
        // shrinking averages colours but not see-through pixels
        let src = [RED, CLEAR, CLEAR, CLEAR].concat();
        let out = scale(&src, 2, 2, 1, 1);
        assert_eq!(&out[..3], &[255, 0, 0]);
        assert_eq!(out[3], 63);
        // odd sizes work too
        assert_eq!(scale(&vec![9u8; 3 * 3 * 4], 3, 3, 2, 2).len(), 16);
        // a wide texture keeps its shape
        let mut w = blank(4, 2);
        w.resize(8);
        assert_eq!((w.w, w.h), (8, 4));
    }

    #[test]
    fn animation_frames() {
        let mut d = blank(2, 2);
        d.stamp(0, 0, RED);
        d.add_frame();
        assert_eq!((d.frames.len(), d.cur), (2, 1));
        assert_eq!(d.px(0, 0), RED);
        d.stamp(0, 0, BLUE);
        d.move_frame(-1);
        assert_eq!(d.cur, 0);
        assert_eq!(d.px(0, 0), BLUE);
        d.move_frame(-1); // already first
        assert_eq!(d.cur, 0);
        assert_eq!(d.strip().len(), 2 * 2 * 2 * 4);
        assert_eq!(d.strip_height(), 4);
        assert_eq!(
            d.anim_params(),
            Some(crate::packs::AnimSave { frametime: 2, interpolate: false, frame_w: 2, frame_h: 2, times: vec![0, 0] })
        );
        d.delete_frame();
        d.delete_frame(); // the last frame cannot be deleted
        assert_eq!(d.frames.len(), 1);
        assert_eq!(d.anim_params(), None);
        d.undo_step();
        d.undo_step();
        assert_eq!(d.frames.len(), 2);
    }

    #[test]
    fn frames_keep_their_own_lengths_through_every_edit() {
        let mut d = Doc::new(2, 2, vec![vec![0; 16], vec![0; 16], vec![0; 16]], 4, false).with_times(vec![0, 10, 0]);
        assert_eq!((d.ticks(0), d.ticks(1), d.ticks(2)), (4, 10, 4));
        // playback: 4 + 10 + 4 ticks, 20 ticks a second
        assert_eq!(d.frame_at(0.0).0, 0);
        assert_eq!(d.frame_at(3.9 / 20.0).0, 0);
        assert_eq!(d.frame_at(4.1 / 20.0).0, 1);
        assert_eq!(d.frame_at(13.9 / 20.0).0, 1);
        assert_eq!(d.frame_at(14.1 / 20.0).0, 2);
        assert_eq!(d.frame_at(18.1 / 20.0).0, 0, "and round again");
        let (a, b, frac) = d.frame_at(9.0 / 20.0);
        assert_eq!((a, b), (1, 2));
        assert!((frac - 0.5).abs() < 0.01);
        // copy, move, delete and undo keep the lengths lined up with the frames
        d.cur = 1;
        d.add_frame();
        assert_eq!(d.times, vec![0, 10, 10, 0]);
        d.move_frame(1);
        d.cur = 0;
        d.delete_frame();
        assert_eq!(d.times.len(), d.frames.len());
        d.undo_step();
        d.undo_step();
        assert_eq!(d.times, vec![0, 10, 10, 0]);
        d.undo_step();
        assert_eq!(d.times, vec![0, 10, 0]);
        assert_eq!(d.anim_params().unwrap().times, vec![0, 10, 0]);
        d.start_over();
        assert_eq!(d.times, vec![0, 10, 0]);
    }

    #[test]
    fn frames_that_are_not_square_are_cut_by_their_own_height() {
        // 2 wide, 6 tall, frames 2x3
        let pix: Vec<u8> = (0..2 * 6 * 4).map(|i| i as u8).collect();
        let (f, t) = split_frames(2, 6, 3, &pix, &[], &[]).unwrap();
        assert_eq!((f.len(), f[0].len(), t), (2, 2 * 3 * 4, vec![0, 0]));
        assert_eq!(f[1][0], pix[2 * 3 * 4]);
        assert!(split_frames(2, 6, 4, &pix, &[], &[]).is_none(), "6 is not a whole number of 4s");
        // order with repeats and times, bad indexes dropped with their time
        let (f, t) = split_frames(2, 6, 3, &pix, &[1, 0, 7, 1], &[5, 0, 9, 3]).unwrap();
        assert_eq!((f.len(), t), (3, vec![5, 0, 3]));
    }

    #[test]
    fn revisions_track_what_changed() {
        let mut d = blank(2, 2);
        d.add_frame();
        let before = d.rev.clone();
        d.stamp(0, 0, RED);
        d.touch();
        assert_ne!(d.rev[1], before[1]);
        assert_eq!(d.rev[0], before[0]);
        d.resize(4);
        assert_ne!(d.rev[0], before[0]);
        assert_eq!(d.rev[0], d.rev[1]);
    }

    #[test]
    fn start_over_shade_clear_replace() {
        let mut d = blank(2, 2);
        d.stamp(0, 0, [100, 100, 100, 255]);
        d.rebase();
        assert!(!d.changed && !d.can_undo());
        d.shade(2.0);
        assert_eq!(d.px(0, 0), [200, 200, 200, 255]);
        d.shade(2.0);
        assert_eq!(d.px(0, 0), [255, 255, 255, 255]);
        d.clear_frame();
        assert_eq!(d.px(0, 0), CLEAR);
        d.start_over();
        assert_eq!(d.px(0, 0), [100, 100, 100, 255]);
        d.replace_with(1, 1, vec![1, 2, 3, 4]);
        assert_eq!((d.w, d.h, d.px(0, 0)), (1, 1, [1, 2, 3, 4]));
    }

    #[test]
    fn palette_orders_by_use() {
        let mut d = blank(3, 1);
        d.stamp(0, 0, RED);
        d.stamp(1, 0, BLUE);
        d.stamp(2, 0, BLUE);
        assert_eq!(d.palette(5), vec![BLUE, RED]);
        assert_eq!(d.palette(1), vec![BLUE]);
    }

    #[test]
    fn strips_split_into_frames() {
        let pix: Vec<u8> = (0..2 * 6 * 4).map(|i| i as u8).collect();
        let f = split_strip(2, 6, &pix, &[]).unwrap();
        assert_eq!(f.len(), 3);
        assert_eq!(f[1][0], 16);
        let g = split_strip(2, 6, &pix, &[2, 0, 9]).unwrap();
        assert_eq!(g.len(), 2);
        assert_eq!(g[0][0], 32);
        assert!(split_strip(2, 2, &pix[..16], &[]).is_none());
        assert!(split_strip(4, 6, &pix, &[]).is_none());
    }

    fn px_at(d: &Doc, x: i32, y: i32) -> Px {
        d.px(x, y)
    }

    #[test]
    fn selection_moves_pixels() {
        let mut d = blank(6, 6);
        d.set(1, 1, RED);
        d.set(2, 1, BLUE);
        d.select_rect((1, 1), (2, 1));
        d.sel_move(2, 3);
        assert_eq!(px_at(&d, 1, 1), CLEAR);
        assert_eq!(px_at(&d, 2, 1), CLEAR);
        assert_eq!(px_at(&d, 3, 4), RED);
        assert_eq!(px_at(&d, 4, 4), BLUE);
        // one undo step brings everything back
        d.undo_step();
        assert_eq!(px_at(&d, 1, 1), RED);
        assert_eq!(px_at(&d, 3, 4), CLEAR);
        assert!(!d.has_selection());
    }

    #[test]
    fn moving_off_the_edge_and_back_keeps_pixels() {
        let mut d = blank(4, 4);
        d.set(0, 0, RED);
        d.select_rect((0, 0), (0, 0));
        d.sel_move(-3, 0);
        assert_eq!(px_at(&d, 0, 0), CLEAR);
        d.sel_move(3, 0);
        assert_eq!(px_at(&d, 0, 0), RED);
    }

    #[test]
    fn quarter_turn_is_clockwise_and_exact() {
        let mut d = blank(4, 4);
        d.set(0, 0, RED); // left pixel of a 2 x 1 box
        d.set(1, 0, BLUE);
        d.select_rect((0, 0), (1, 0));
        d.sel_turn(90.0);
        let before: Vec<Px> = (0..4).flat_map(|y| (0..4).map(move |x| (x, y))).map(|(x, y)| px_at(&d, x, y)).collect();
        assert_eq!(before.iter().filter(|p| p[3] > 0).count(), 2);
        assert_eq!(px_at(&d, 1, 0), RED);
        assert_eq!(px_at(&d, 1, 1), BLUE);
        // four quarter turns are the identity
        d.sel_turn(90.0);
        d.sel_turn(90.0);
        d.sel_turn(90.0);
        assert_eq!(d.sel_angle(), 0.0);
        assert_eq!(px_at(&d, 1, 0), BLUE);
        assert_eq!(px_at(&d, 0, 0), RED);
        assert_eq!(px_at(&d, 1, 1), CLEAR);
    }

    #[test]
    fn square_quarter_turns_match_rotate() {
        let mut a = blank(4, 4);
        for i in 0..16usize {
            a.frames[0][i * 4..i * 4 + 4].copy_from_slice(&[i as u8 * 10 + 5, 1, 2, 255]);
        }
        let mut b = Doc::new(4, 4, a.frames.clone(), 2, false);
        a.rotate();
        b.select_all();
        b.sel_turn(90.0);
        assert_eq!(a.frames[0], b.frames[0]);
    }

    #[test]
    fn free_turn_keeps_pixel_count_and_flip_works() {
        let mut d = blank(9, 9);
        for y in 3..6 {
            for x in 3..6 {
                d.set(x, y, RED);
            }
        }
        d.select_rect((3, 3), (5, 5));
        d.sel_set_angle(45.0);
        let n = d.frames[0].chunks(4).filter(|p| p[3] == 255).count();
        assert!(n >= 7 && n <= 13, "{}", n);
        d.sel_set_angle(0.0);
        assert_eq!(d.frames[0].chunks(4).filter(|p| p[3] == 255).count(), 9);

        let mut f = blank(4, 4);
        f.set(0, 0, RED);
        f.set(1, 0, BLUE);
        f.select_rect((0, 0), (1, 0));
        f.sel_flip(true);
        assert_eq!(px_at(&f, 0, 0), BLUE);
        assert_eq!(px_at(&f, 1, 0), RED);
    }

    #[test]
    fn deselect_keeps_pixels_and_delete_removes_them() {
        let mut d = blank(4, 4);
        d.set(0, 0, RED);
        d.select_rect((0, 0), (0, 0));
        d.sel_move(1, 1);
        d.deselect();
        assert_eq!(px_at(&d, 1, 1), RED);
        d.select_rect((1, 1), (1, 1));
        d.sel_delete();
        assert_eq!(px_at(&d, 1, 1), CLEAR);
        assert!(!d.has_selection());
    }

    #[test]
    fn selection_geometry() {
        let mut d = blank(8, 8);
        d.select_rect((2, 2), (5, 3));
        let g = d.sel_geom().unwrap();
        assert!(g.contains(3.0, 2.5) && !g.contains(7.0, 2.5));
        d.sel_set_angle(90.0);
        let g = d.sel_geom().unwrap();
        assert!(g.contains(g.cx, g.cy + 1.5) && !g.contains(g.cx + 1.5, g.cy));
    }

    #[test]
    fn copy_and_paste() {
        let mut a = blank(4, 4);
        a.set(0, 0, RED);
        a.set(1, 0, BLUE);
        // nothing selected: the whole frame
        let (w, h, p, whole) = a.copy_source().unwrap();
        assert!(whole && (w, h) == (4, 4));
        // a selection: just that box
        a.select_rect((0, 0), (1, 0));
        let (w, h, p2, whole2) = a.copy_source().unwrap();
        assert!(!whole2 && (w, h) == (2, 1));
        assert_eq!(&p2[0..4], &RED);
        // a turned selection copies as turned
        a.sel_turn(90.0);
        let (w, h, p3, _) = a.copy_source().unwrap();
        assert_eq!((w, h), (1, 2));
        assert_eq!(&p3[0..4], &RED);
        assert_eq!(&p3[4..8], &BLUE);

        // paste a whole texture: replaces, floats, undoes in one step
        let mut b = blank(4, 4);
        b.set(3, 3, BLUE);
        b.paste(4, 4, p, true);
        assert_eq!(px_at(&b, 0, 0), RED);
        assert_eq!(px_at(&b, 3, 3), CLEAR);
        b.sel_move(1, 0);
        assert_eq!(px_at(&b, 1, 0), RED);
        b.undo_step();
        assert_eq!(px_at(&b, 3, 3), BLUE);
        assert_eq!(px_at(&b, 1, 0), CLEAR);

        // paste a piece: lands in the middle, keeps what was underneath
        let mut c = blank(4, 4);
        c.set(0, 0, BLUE);
        c.paste(2, 1, p2, false);
        assert_eq!(px_at(&c, 0, 0), BLUE);
        assert_eq!(px_at(&c, 1, 1), RED);
        assert_eq!(px_at(&c, 2, 1), BLUE);
    }
}
