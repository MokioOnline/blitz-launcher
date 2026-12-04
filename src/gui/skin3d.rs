//! A small software renderer for the player model: Minecraft's box-UV skin layout, overlay
//! layers, slim arms, cape, a depth buffer and nearest-pixel textures. No GPU, no extra libraries.

use std::sync::Arc;

use super::images::Rgba;

type M4 = [f32; 16];

fn m4mul(a: &M4, b: &M4) -> M4 {
    let mut o = [0f32; 16];
    for c in 0..4 {
        for r in 0..4 {
            let mut s = 0f32;
            for k in 0..4 {
                s += a[k * 4 + r] * b[c * 4 + k];
            }
            o[c * 4 + r] = s;
        }
    }
    o
}

fn m4persp(f: f32, a: f32, n: f32, fa: f32) -> M4 {
    let t = 1.0 / (f / 2.0).tan();
    [t / a, 0., 0., 0., 0., t, 0., 0., 0., 0., (fa + n) / (n - fa), -1., 0., 0., 2. * fa * n / (n - fa), 0.]
}

fn m4tr(x: f32, y: f32, z: f32) -> M4 {
    [1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1., 0., x, y, z, 1.]
}

fn m4rx(a: f32) -> M4 {
    let (s, c) = a.sin_cos();
    [1., 0., 0., 0., 0., c, s, 0., 0., -s, c, 0., 0., 0., 0., 1.]
}

fn m4ry(a: f32) -> M4 {
    let (s, c) = a.sin_cos();
    [c, 0., -s, 0., 0., 1., 0., 0., s, 0., c, 0., 0., 0., 0., 1.]
}

#[derive(Clone, Copy)]
struct Face {
    c: [[f32; 3]; 4],
    uv: [[f32; 2]; 4],
    s: f32,
}

struct Part {
    name: &'static str,
    faces: [Face; 6],
    pivot: [f32; 3],
    rel: [f32; 3],
    tex: Arc<Rgba>,
}

pub struct SkinModel {
    parts: Vec<Part>,
}

struct Fd {
    c: [[f32; 3]; 4],
    r: [f32; 4],
    s: f32,
}

#[allow(clippy::too_many_arguments)]
fn box_faces(u: f32, v: f32, w: f32, h: f32, d: f32, grow: f32, mirror: bool, tw: f32, th: f32) -> [Face; 6] {
    let (hx, hy, hz) = (w / 2. + grow, h / 2. + grow, d / 2. + grow);
    let mut fs = [
        Fd { c: [[-hx, hy, hz], [hx, hy, hz], [hx, -hy, hz], [-hx, -hy, hz]], r: [u + d, v + d, w, h], s: 1.0 },
        Fd { c: [[hx, hy, -hz], [-hx, hy, -hz], [-hx, -hy, -hz], [hx, -hy, -hz]], r: [u + 2. * d + w, v + d, w, h], s: 0.78 },
        Fd { c: [[-hx, hy, -hz], [-hx, hy, hz], [-hx, -hy, hz], [-hx, -hy, -hz]], r: [u, v + d, d, h], s: 0.86 },
        Fd { c: [[hx, hy, hz], [hx, hy, -hz], [hx, -hy, -hz], [hx, -hy, hz]], r: [u + d + w, v + d, d, h], s: 0.86 },
        Fd { c: [[-hx, hy, -hz], [hx, hy, -hz], [hx, hy, hz], [-hx, hy, hz]], r: [u + d, v, w, d], s: 1.05 },
        Fd { c: [[-hx, -hy, hz], [hx, -hy, hz], [hx, -hy, -hz], [-hx, -hy, -hz]], r: [u + d + w, v, w, d], s: 0.6 },
    ];
    if mirror {
        let a = fs[2].r;
        fs[2].r = fs[3].r;
        fs[3].r = a;
    }
    let mut out = [Face { c: [[0.; 3]; 4], uv: [[0.; 2]; 4], s: 1.0 }; 6];
    for (i, f) in fs.iter().enumerate() {
        let (mut x0, mut x1) = (f.r[0] / tw, (f.r[0] + f.r[2]) / tw);
        let (y0, y1) = (f.r[1] / th, (f.r[1] + f.r[3]) / th);
        if mirror {
            std::mem::swap(&mut x0, &mut x1);
        }
        out[i] = Face { c: f.c, uv: [[x0, y0], [x1, y0], [x1, y1], [x0, y1]], s: f.s };
    }
    out
}

/// Lay out the model for a skin image (64x64 or legacy 64x32).
pub fn build_skin(skin: &Arc<Rgba>, slim: bool, cape: Option<&Arc<Rgba>>) -> SkinModel {
    let mut parts: Vec<Part> = Vec::new();
    let (tw, th) = (skin.w as f32, skin.h as f32);
    let modern = skin.h >= 64;
    let aw: f32 = if slim { 3.0 } else { 4.0 };

    let mut add = |name: &'static str, u: f32, v: f32, w: f32, h: f32, d: f32, c: [f32; 3], pv: [f32; 3], grow: f32, mirror: bool| {
        parts.push(Part {
            name,
            faces: box_faces(u, v, w, h, d, grow, mirror, tw, th),
            pivot: pv,
            rel: [c[0] - pv[0], c[1] - pv[1], c[2] - pv[2]],
            tex: skin.clone(),
        });
    };

    // (name, u, v, w, h, d, centre, pivot, overlay u, overlay v, has overlay, mirror)
    let mut part = |name: &'static str,
                    u: f32,
                    v: f32,
                    w: f32,
                    h: f32,
                    d: f32,
                    c: [f32; 3],
                    pv: [f32; 3],
                    ou: f32,
                    ov: f32,
                    has_ov: bool,
                    mirror: bool| {
        add(name, u, v, w, h, d, c, pv, 0.0, mirror);
        if modern && has_ov {
            let g = if name == "head" { 0.5 } else { 0.25 };
            add(name, ou, ov, w, h, d, c, pv, g, false);
        }
    };

    part("head", 0., 0., 8., 8., 8., [0., 28., 0.], [0., 24., 0.], 32., 0., true, false);
    part("body", 16., 16., 8., 12., 4., [0., 18., 0.], [0., 24., 0.], 16., 32., true, false);
    part("rarm", 40., 16., aw, 12., 4., [-(4. + aw / 2.), 18., 0.], [-(4. + aw / 2.), 22., 0.], 40., 32., true, false);
    let (lu, lv) = if modern { (32., 48.) } else { (40., 16.) };
    part("larm", lu, lv, aw, 12., 4., [4. + aw / 2., 18., 0.], [4. + aw / 2., 22., 0.], 48., 48., modern, !modern);
    part("rleg", 0., 16., 4., 12., 4., [-2., 6., 0.], [-2., 12., 0.], 0., 32., true, false);
    let (l2u, l2v) = if modern { (16., 48.) } else { (0., 16.) };
    part("lleg", l2u, l2v, 4., 12., 4., [2., 6., 0.], [2., 12., 0.], 0., 48., modern, !modern);

    if let Some(cp) = cape {
        parts.push(Part {
            name: "cape",
            faces: box_faces(0., 0., 10., 16., 1., 0., false, cp.w as f32, cp.h as f32),
            pivot: [0., 24., -2.],
            rel: [0., -8., -0.5],
            tex: cp.clone(),
        });
    }
    SkinModel { parts }
}

pub struct SkinView {
    pub yaw: f32,
    pub pitch: f32,
    pub zoom: f32,
    pub spin: bool,
    pub walk: bool,
    pub idle_at: f64,
}

impl SkinView {
    pub fn new() -> SkinView {
        SkinView { yaw: 0.55, pitch: 0.12, zoom: 1.0, spin: true, walk: false, idle_at: 0.0 }
    }
    pub fn reset(&mut self) {
        self.yaw = 0.55;
        self.pitch = 0.12;
        self.zoom = 1.0;
    }
}

fn part_angle(name: &str, walk: bool, t: f32) -> f32 {
    if walk {
        let sw = (t * 5.0).sin();
        match name {
            "rarm" => sw * 0.85,
            "larm" => -sw * 0.85,
            "rleg" => -sw * 0.8,
            "lleg" => sw * 0.8,
            "cape" => 0.1 + sw.abs() * 0.25,
            _ => 0.0,
        }
    } else {
        let br = (t * 1.7).sin() * 0.035;
        match name {
            "rarm" => br,
            "larm" => -br,
            "head" => (t * 0.9).sin() * 0.05,
            "cape" => 0.1 + 0.03 * (t * 1.7).sin(),
            _ => 0.0,
        }
    }
}

impl SkinModel {
    /// Draw the model at w*h (supersampled 2x) and return straight-alpha RGBA bytes.
    pub fn render(&self, w: usize, h: usize, v: &SkinView, t: f32) -> Vec<u8> {
        const SS: usize = 2;
        let (ww, hh) = (w * SS, h * SS);
        let mut col = vec![0u32; ww * hh]; // 0 = empty, else 0xAARRGGBB with alpha 255
        let mut zb = vec![2f32; ww * hh];
        let p = m4persp(0.5, w as f32 / h as f32, 1.0, 300.0);
        let view = m4mul(
            &m4tr(0., 0., -94. / v.zoom),
            &m4mul(&m4rx(v.pitch), &m4mul(&m4ry(v.yaw), &m4tr(0., -16., 0.))),
        );
        for part in &self.parts {
            let mut m = m4tr(part.pivot[0], part.pivot[1], part.pivot[2]);
            let a = part_angle(part.name, v.walk, t);
            match part.name {
                "cape" => m = m4mul(&m, &m4mul(&m4rx(a), &m4ry(std::f32::consts::PI))),
                "head" => m = m4mul(&m, &m4ry(a)),
                _ => {
                    if a != 0.0 {
                        m = m4mul(&m, &m4rx(a));
                    }
                }
            }
            if part.name == "cape" {
                m = m4mul(&m, &m4tr(0., part.rel[1], 0.5));
            } else {
                m = m4mul(&m, &m4tr(part.rel[0], part.rel[1], part.rel[2]));
            }
            let mvp = m4mul(&p, &m4mul(&view, &m));
            for f in &part.faces {
                let mut sx = [0f32; 4];
                let mut sy = [0f32; 4];
                let mut sz = [0f32; 4];
                let mut iw = [0f32; 4];
                for i in 0..4 {
                    let (x, y, z) = (f.c[i][0], f.c[i][1], f.c[i][2]);
                    let cx = mvp[0] * x + mvp[4] * y + mvp[8] * z + mvp[12];
                    let cy = mvp[1] * x + mvp[5] * y + mvp[9] * z + mvp[13];
                    let cz = mvp[2] * x + mvp[6] * y + mvp[10] * z + mvp[14];
                    let cw = mvp[3] * x + mvp[7] * y + mvp[11] * z + mvp[15];
                    sx[i] = (cx / cw * 0.5 + 0.5) * ww as f32;
                    sy[i] = (1.0 - (cy / cw * 0.5 + 0.5)) * hh as f32;
                    sz[i] = cz / cw;
                    iw[i] = 1.0 / cw;
                }
                for tri in [[0usize, 1, 2], [0, 2, 3]] {
                    raster_tri(&mut col, &mut zb, ww, hh, &part.tex, f, tri, &sx, &sy, &sz, &iw);
                }
            }
        }
        let mut out = vec![0u8; w * h * 4];
        for y in 0..h {
            for x in 0..w {
                let (mut r, mut g, mut b, mut n) = (0u32, 0u32, 0u32, 0u32);
                for j in 0..SS {
                    for i in 0..SS {
                        let c = col[(y * SS + j) * ww + x * SS + i];
                        if c != 0 {
                            r += (c >> 16) & 255;
                            g += (c >> 8) & 255;
                            b += c & 255;
                            n += 1;
                        }
                    }
                }
                if n > 0 {
                    let o = (y * w + x) * 4;
                    out[o] = (r / n) as u8;
                    out[o + 1] = (g / n) as u8;
                    out[o + 2] = (b / n) as u8;
                    out[o + 3] = (n * 255 / (SS * SS) as u32) as u8;
                }
            }
        }
        out
    }
}

#[allow(clippy::too_many_arguments)]
fn raster_tri(
    col: &mut [u32],
    zb: &mut [f32],
    ww: usize,
    hh: usize,
    tex: &Rgba,
    f: &Face,
    t: [usize; 3],
    sx: &[f32; 4],
    sy: &[f32; 4],
    sz: &[f32; 4],
    iw: &[f32; 4],
) {
    let (a, b, c) = (t[0], t[1], t[2]);
    let minx = sx[a].min(sx[b]).min(sx[c]).floor().max(0.0) as usize;
    let maxx = (sx[a].max(sx[b]).max(sx[c]).ceil().max(0.0) as usize).min(ww - 1);
    let miny = sy[a].min(sy[b]).min(sy[c]).floor().max(0.0) as usize;
    let maxy = (sy[a].max(sy[b]).max(sy[c]).ceil().max(0.0) as usize).min(hh - 1);
    let area = (sx[b] - sx[a]) * (sy[c] - sy[a]) - (sx[c] - sx[a]) * (sy[b] - sy[a]);
    if area == 0.0 || !area.is_finite() {
        return;
    }
    for y in miny..=maxy {
        for x in minx..=maxx {
            let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
            let w0 = ((sx[b] - px) * (sy[c] - py) - (sx[c] - px) * (sy[b] - py)) / area;
            let w1 = ((sx[c] - px) * (sy[a] - py) - (sx[a] - px) * (sy[c] - py)) / area;
            let w2 = 1.0 - w0 - w1;
            if w0 < 0.0 || w1 < 0.0 || w2 < 0.0 {
                continue;
            }
            let z = w0 * sz[a] + w1 * sz[b] + w2 * sz[c];
            let i = y * ww + x;
            if z >= zb[i] {
                continue;
            }
            let ip = w0 * iw[a] + w1 * iw[b] + w2 * iw[c];
            let u = (w0 * f.uv[a][0] * iw[a] + w1 * f.uv[b][0] * iw[b] + w2 * f.uv[c][0] * iw[c]) / ip;
            let v = (w0 * f.uv[a][1] * iw[a] + w1 * f.uv[b][1] * iw[b] + w2 * f.uv[c][1] * iw[c]) / ip;
            let tx = ((u * tex.w as f32) as i64).clamp(0, tex.w as i64 - 1) as usize;
            let ty = ((v * tex.h as f32) as i64).clamp(0, tex.h as i64 - 1) as usize;
            let o = (ty * tex.w + tx) * 4;
            let p = &tex.pix[o..o + 4];
            if p[3] < 26 {
                continue;
            }
            zb[i] = z;
            let s = f.s;
            let r = ((p[0] as f32) * s).min(255.0) as u32;
            let g = ((p[1] as f32) * s).min(255.0) as u32;
            let bl = ((p[2] as f32) * s).min(255.0) as u32;
            col[i] = 0xFF00_0000 | (r << 16) | (g << 8) | bl;
        }
    }
}
