//! Removing something from a photo: the window a fill model sees, and putting its answer back.
//!
//! A fill (inpainting) model works on a small square. Pixelift cuts a window around the hole
//! with enough surroundings for the model to continue them, squeezes it to the model's size,
//! and after the model answers, blends only the hole (slightly grown, feathered) back into the
//! full-resolution photo, matching the colour and grain of what is around it. Every pixel away
//! from the hole stays the original.

use rayon::prelude::*;

use crate::analyze::noise_floor;
use crate::color::{Planes, Space, linear_to_oklab, oklab_to_linear, srgb_eotf};
use crate::error::{Error, Result};
use crate::matte::{Mask, Rect, planes_raster};
use crate::ops;
use crate::source::Raster;

/// How much surrounding context the window holds, as a multiple of the hole's size.
const CONTEXT: f32 = 2.2;

/// Mask value from which a pixel belongs to the hole: the same for what the model fills, what
/// is rebuilt from the photo and what replaces the photo, so no soft edge keeps the model's soft fill.
const HOLE_AT: f32 = 0.3;

/// The square (where the frame allows) window around `hole` (in frame pixels) that a fill model
/// working at `model_size` should see. Small holes get at least `model_size` pixels of real
/// resolution; large ones are seen whole with context, at reduced resolution.
pub fn window(hole: Rect, w: usize, h: usize, model_size: usize) -> Rect {
    let side = ((hole.w().max(hole.h()) as f32 * CONTEXT) as usize).max(model_size).min(w.max(h));
    let (sw, sh) = (side.min(w), side.min(h));
    let cx = (hole.x0 + hole.x1) / 2;
    let cy = (hole.y0 + hole.y1) / 2;
    let x0 = cx.saturating_sub(sw / 2).min(w - sw);
    let y0 = cy.saturating_sub(sh / 2).min(h - sh);
    Rect { x0, y0, x1: x0 + sw, y1: y0 + sh }
}

/// The hole inside `win` at full resolution, grown so it covers the object's soft edge and any
/// shadow the person's brush just missed. `hole` covers the whole frame at any resolution.
pub fn hole_in_window(hole: &Mask, win: Rect, w: usize, h: usize) -> Mask {
    let (ww, wh) = (win.w(), win.h());
    let v = (0..ww * wh)
        .into_par_iter()
        .map(|i| {
            let (x, y) = (win.x0 + i % ww, win.y0 + i / ww);
            hole.sample((x as f32 + 0.5) / w as f32, (y as f32 + 0.5) / h as f32)
        })
        .collect();
    let m = Mask { w: ww, h: wh, v };
    m.dilated(((ww.max(wh) as f32) * 0.012).ceil() as usize)
}

/// The window and its hole as model input: RGB sRGB-encoded 0–1 interleaved (HWC), and the
/// hole as 0/1, both `size`×`size`.
pub fn model_input(base: &Raster, win: Rect, hole: &Mask, size: usize) -> Result<(Vec<f32>, Vec<f32>)> {
    if win.is_empty() {
        return Err(Error::Invalid("vùng cần xoá rỗng".into()));
    }
    let rgb = crate::matte::square_input(base, win, size)?;
    let m = hole.resized(size, size);
    let mask = m.v.iter().map(|&v| if v > HOLE_AT { 1.0 } else { 0.0 }).collect();
    Ok((rgb, mask))
}

/// Blend the model's answer (`patch`: `size`×`size` RGB, sRGB-encoded 0–1, HWC) back into
/// `base` inside `win`, where `hole` (the window-sized mask from [`hole_in_window`]) is set.
pub fn blend(base: &Raster, win: Rect, patch: &[f32], size: usize, hole: &Mask, seed: u32) -> Result<(Raster, String)> {
    if patch.len() != size * size * 3 || hole.w != win.w() || hole.h != win.h() {
        return Err(Error::Invalid("kết quả vá không khớp kích thước".into()));
    }
    let (ww, wh) = (win.w(), win.h());
    let mut planes = Planes::new(size, size, Space::LinearRgb);
    for (i, px) in patch.chunks_exact(3).enumerate() {
        for k in 0..3 {
            planes.c[k][i] = srgb_eotf(px[k].clamp(0.0, 1.0));
        }
    }
    let (mut p, _) = planes_raster(planes, None).resized(ww, wh)?.region(0, wh);
    let (b, _) = base.rect(win.x0, win.y0, win.x1, win.y1);
    let scale = ww.max(wh) as f32 / size as f32;
    // A fill made at reduced resolution is only a guide: its pixels are rebuilt from the photo.
    let detailed = scale > 1.3 && synthesize(&b, &mut p, hole, scale, seed);
    let feather = (ww.max(wh) as f32 * 0.004).max(1.0);
    let bin = Mask { w: hole.w, h: hole.h, v: hole.v.iter().map(|&v| if v > HOLE_AT { 1.0 } else { 0.0 }).collect() };
    let soft = bin.feathered(feather);
    // Inside the hole the patch is used fully; the feather only extends outward.
    let weight: Vec<f32> =
        soft.v.iter().zip(&hole.v).map(|(&s, &h)| if h > HOLE_AT { 1.0 } else { s.clamp(0.0, 1.0) }).collect();

    // Colour drift: on a ring just outside the hole the model should have kept the photo.
    let ring = bin.dilated((feather * 4.0).ceil() as usize);
    let (mut d, mut n) = ([0.0f64; 3], 0.0f64);
    for i in 0..ww * wh {
        if ring.v[i] > 0.5 && weight[i] < 0.01 {
            let pl = linear_to_oklab(p.c[0][i].max(0.0), p.c[1][i].max(0.0), p.c[2][i].max(0.0));
            let bl = linear_to_oklab(b.c[0][i].max(0.0), b.c[1][i].max(0.0), b.c[2][i].max(0.0));
            d[0] += (pl.0 - bl.0) as f64;
            d[1] += (pl.1 - bl.1) as f64;
            d[2] += (pl.2 - bl.2) as f64;
            n += 1.0;
        }
    }
    let drift = if detailed {
        // Synthesised pixels are the photo's own: no model colour drift to undo.
        [0.0; 3]
    } else if n > 0.0 {
        [(d[0] / n) as f32, (d[1] / n) as f32, (d[2] / n) as f32]
    } else {
        [0.0; 3]
    };

    // Grain: the photo's around the hole versus the (smoother) patch.
    let lum = |q: &Planes| -> Vec<f32> {
        (0..ww * wh).map(|i| linear_to_oklab(q.c[0][i].max(0.0), q.c[1][i].max(0.0), q.c[2][i].max(0.0)).0).collect()
    };
    let sigma_b = noise_floor(&lum(&b), ww, wh);
    let sigma_p = noise_floor(&lum(&p), ww, wh);
    // Synthesised pixels carry the photo's own grain already.
    let grain = if detailed { 0.0 } else { (sigma_b * sigma_b - sigma_p * sigma_p).max(0.0).sqrt().min(0.03) };

    let mut out = b.clone();
    for i in 0..ww * wh {
        let wt = weight[i];
        if wt <= 0.0 {
            continue;
        }
        let (x, y) = ((win.x0 + i % ww) as u32, (win.y0 + i / ww) as u32);
        let (l, a, bb) = linear_to_oklab(p.c[0][i].max(0.0), p.c[1][i].max(0.0), p.c[2][i].max(0.0));
        let nz = if grain > 0.0 { ops::grain_value(x, y, seed) * grain } else { 0.0 };
        let (r, g, bl) = oklab_to_linear((l - drift[0] + nz).max(0.0), a - drift[1], bb - drift[2]);
        let fill = [r.max(0.0), g.max(0.0), bl.max(0.0)];
        for k in 0..3 {
            out.c[k][i] = b.c[k][i] * (1.0 - wt) + fill[k] * wt;
        }
    }
    let mut note = String::new();
    if detailed {
        note.push_str(&format!(
            "Vùng xoá lớn: bố cục được dựng ở độ phân giải thấp hơn ảnh khoảng {scale:.1} lần, rồi từng điểm ảnh được lấy lại từ các mảng thật của chính ảnh. "
        ));
    } else if scale > 1.4 {
        note.push_str(&format!(
            "Vùng xoá lớn nên phần vá được dựng ở độ phân giải thấp hơn ảnh khoảng {scale:.1} lần và có thể mềm hơn xung quanh. "
        ));
    }
    Ok((base.with_rect(win.x0, win.y0, &out, None, seed), note.trim().to_string()))
}

/// Deterministic xorshift generator for the patch search (seeded, so results repeat).
struct Rng(u32);

impl Rng {
    fn new(seed: u32) -> Self {
        Rng(seed.wrapping_mul(2_654_435_761).max(1))
    }
    fn next(&mut self) -> u32 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.0 = x;
        x
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() as usize) % n.max(1)
    }
}

/// Patch radius of the synthesis (7×7 patches).
const PR: isize = 3;
/// Rows of the search grid one worker scans in sequence.
const BAND: usize = 16;
/// Largest window, in pixels, synthesised at full resolution.
const MAX_SYNTH_PIXELS: usize = 9_000_000;
/// Cost of taking a patch from far away, per squared fraction of the window, vertically and
/// horizontally. In a photo the size of texture changes with depth, which mostly follows the
/// height in the frame (near grass has coarse blades, far grass fine ones), so a patch from the
/// same height is preferred.
const FAR_Y: f32 = 0.5;
const FAR_X: f32 = 0.02;

/// One level of the synthesis pyramid: the window at 1/2^k of its size.
struct Level {
    w: usize,
    h: usize,
    /// Linear RGB: the photo outside the hole, the current estimate inside it.
    cur: Vec<[f32; 3]>,
    /// `cur`, sRGB-encoded, so patch distances are perceptual.
    enc: Vec<[f32; 3]>,
    /// The model's fill, sRGB-encoded.
    guide: Vec<[f32; 3]>,
    hole: Vec<bool>,
}

fn encode3(p: [f32; 3]) -> [f32; 3] {
    [
        crate::color::encode_srgb(p[0].max(0.0)),
        crate::color::encode_srgb(p[1].max(0.0)),
        crate::color::encode_srgb(p[2].max(0.0)),
    ]
}

impl Level {
    fn from_planes(base: &Planes, guide: &Planes, hole: &Mask) -> Level {
        let (w, h) = (base.w, base.h);
        let hole: Vec<bool> = hole.v.iter().map(|&v| v > HOLE_AT).collect();
        let cur: Vec<[f32; 3]> = (0..w * h)
            .map(|i| {
                let src = if hole[i] { guide } else { base };
                [src.c[0][i], src.c[1][i], src.c[2][i]]
            })
            .collect();
        let g: Vec<[f32; 3]> = (0..w * h).map(|i| encode3([guide.c[0][i], guide.c[1][i], guide.c[2][i]])).collect();
        let enc = cur.par_iter().map(|&p| encode3(p)).collect();
        Level { w, h, cur, enc, guide: g, hole }
    }

    /// Half size (area average). A coarse pixel is hole if any of its children is.
    fn halved(&self, guide_lin: &[[f32; 3]]) -> (Level, Vec<[f32; 3]>) {
        let (w, h) = ((self.w / 2).max(1), (self.h / 2).max(1));
        let mut cur = vec![[0.0f32; 3]; w * h];
        let mut glin = vec![[0.0f32; 3]; w * h];
        let mut hole = vec![false; w * h];
        for y in 0..h {
            for x in 0..w {
                let (mut s, mut g, mut n, mut any) = ([0.0f32; 3], [0.0f32; 3], 0.0f32, false);
                for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                    let (fx, fy) = ((2 * x + dx).min(self.w - 1), (2 * y + dy).min(self.h - 1));
                    let i = fy * self.w + fx;
                    any |= self.hole[i];
                    for k in 0..3 {
                        s[k] += self.cur[i][k];
                        g[k] += guide_lin[i][k];
                    }
                    n += 1.0;
                }
                let j = y * w + x;
                cur[j] = [s[0] / n, s[1] / n, s[2] / n];
                glin[j] = [g[0] / n, g[1] / n, g[2] / n];
                hole[j] = any;
            }
        }
        // Inside the hole the coarse estimate starts from the model's fill.
        for j in 0..w * h {
            if hole[j] {
                cur[j] = glin[j];
            }
        }
        let enc = cur.par_iter().map(|&p| encode3(p)).collect();
        let guide = glin.par_iter().map(|&p| encode3(p)).collect();
        (Level { w, h, cur, enc, guide, hole }, glin)
    }
}

/// Where patches may be copied from: centres whose whole patch is inside the window and
/// outside the hole.
fn sources(l: &Level) -> Vec<bool> {
    let (w, h) = (l.w as isize, l.h as isize);
    // Distance to the nearest hole pixel along rows, then columns (a square dilation).
    let mut row = vec![false; l.w * l.h];
    for y in 0..h {
        for x in 0..w {
            row[(y * w + x) as usize] = (-PR..=PR).any(|d| {
                let xx = x + d;
                xx < 0 || xx >= w || l.hole[(y * w + xx) as usize]
            });
        }
    }
    let mut ok = vec![false; l.w * l.h];
    for y in 0..h {
        for x in 0..w {
            let blocked = (-PR..=PR).any(|d| {
                let yy = y + d;
                yy < 0 || yy >= h || row[(yy * w + x) as usize]
            });
            ok[(y * w + x) as usize] = !blocked;
        }
    }
    ok
}

/// The rectangle of patch centres whose patch touches the hole, as (x0, y0, x1, y1).
fn target_box(l: &Level) -> Option<(usize, usize, usize, usize)> {
    let (mut x0, mut y0, mut x1, mut y1) = (usize::MAX, usize::MAX, 0, 0);
    for y in 0..l.h {
        for x in 0..l.w {
            if l.hole[y * l.w + x] {
                x0 = x0.min(x);
                y0 = y0.min(y);
                x1 = x1.max(x + 1);
                y1 = y1.max(y + 1);
            }
        }
    }
    if x0 == usize::MAX {
        return None;
    }
    let r = PR as usize;
    Some((x0.saturating_sub(r), y0.saturating_sub(r), (x1 + r).min(l.w), (y1 + r).min(l.h)))
}

/// Patch distance between target centre (tx, ty) and source centre (sx, sy), per pixel, with
/// the model's fill weighted by `lambda` inside the hole. Stops early above `best`.
#[allow(clippy::too_many_arguments)]
fn patch_distance(l: &Level, tx: isize, ty: isize, sx: isize, sy: isize, lambda: f32, best: f32) -> f32 {
    let (w, h) = (l.w as isize, l.h as isize);
    let (fy, fx) = ((sy - ty) as f32 / l.h as f32, (sx - tx) as f32 / l.w as f32);
    let prior = FAR_Y * fy * fy + FAR_X * fx * fx;
    if prior >= best {
        return f32::INFINITY;
    }
    let (mut d, mut n) = (0.0f32, 0.0f32);
    let limit = (best - prior) * ((2 * PR + 1) * (2 * PR + 1)) as f32;
    for dy in -PR..=PR {
        let (yt, ys) = (ty + dy, sy + dy);
        if yt < 0 || yt >= h {
            continue;
        }
        for dx in -PR..=PR {
            let xt = tx + dx;
            if xt < 0 || xt >= w {
                continue;
            }
            let it = (yt * w + xt) as usize;
            let is = (ys * w + sx + dx) as usize;
            let (a, b) = (l.enc[it], l.enc[is]);
            d += (a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2);
            if lambda > 0.0 && l.hole[it] {
                let g = l.guide[it];
                d += lambda * ((g[0] - b[0]).powi(2) + (g[1] - b[1]).powi(2) + (g[2] - b[2]).powi(2));
            }
            n += 1.0;
            if d > limit {
                return f32::INFINITY;
            }
        }
    }
    if n > 0.0 { d / n + prior } else { f32::INFINITY }
}

/// The nearest-neighbour field over the target box: for each target centre, the source centre
/// (index into the level) and its distance.
struct Field {
    bx: (usize, usize, usize, usize),
    src: Vec<u32>,
    dist: Vec<f32>,
}

impl Field {
    fn bw(&self) -> usize {
        self.bx.2 - self.bx.0
    }
    fn is_target(l: &Level, x: usize, y: usize) -> bool {
        let (w, h) = (l.w as isize, l.h as isize);
        (-PR..=PR).any(|dy| {
            (-PR..=PR).any(|dx| {
                let (xx, yy) = (x as isize + dx, y as isize + dy);
                xx >= 0 && yy >= 0 && xx < w && yy < h && l.hole[(yy * w + xx) as usize]
            })
        })
    }
}

/// One PatchMatch pass (propagation and random search) over the field, bands in parallel.
fn search(l: &Level, ok: &[bool], pool: &[u32], f: &mut Field, lambda: f32, seed: u32) {
    let (bx0, by0, _, _) = f.bx;
    let bw = f.bw();
    let reverse = seed % 2 == 1;
    let (w, h) = (l.w as isize, l.h as isize);
    let radius0 = l.w.max(l.h) as isize;
    f.src.par_chunks_mut(bw * BAND).zip(f.dist.par_chunks_mut(bw * BAND)).enumerate().for_each(
        |(band, (src, dist))| {
            let mut rng = Rng::new(seed ^ (band as u32).wrapping_mul(0x9E37_79B9));
            let rows = src.len() / bw;
            let try_s = |s: isize, sy: isize, tx: isize, ty: isize, cur: &mut (u32, f32)| {
                if s < 0 || sy < 0 || s >= w || sy >= h {
                    return;
                }
                let si = (sy * w + s) as usize;
                if !ok[si] || si as u32 == cur.0 {
                    return;
                }
                let d = patch_distance(l, tx, ty, s, sy, lambda, cur.1);
                if d < cur.1 {
                    *cur = (si as u32, d);
                }
            };
            for r in 0..rows {
                let ry = if reverse { rows - 1 - r } else { r };
                for c in 0..bw {
                    let rx = if reverse { bw - 1 - c } else { c };
                    let k = ry * bw + rx;
                    if src[k] == u32::MAX {
                        continue;
                    }
                    let (tx, ty) = ((bx0 + rx) as isize, (by0 + band * BAND + ry) as isize);
                    let mut cur = (src[k], dist[k]);
                    let step: isize = if reverse { 1 } else { -1 };
                    // Propagation: the already-visited neighbours' matches, shifted back.
                    let nx = rx as isize + step;
                    if nx >= 0 && (nx as usize) < bw && src[ry * bw + nx as usize] != u32::MAX {
                        let s = src[ry * bw + nx as usize] as isize;
                        try_s(s % w - step, s / w, tx, ty, &mut cur);
                    }
                    let ny = ry as isize + step;
                    if ny >= 0 && (ny as usize) < rows && src[ny as usize * bw + rx] != u32::MAX {
                        let s = src[ny as usize * bw + rx] as isize;
                        try_s(s % w, s / w - step, tx, ty, &mut cur);
                    }
                    // Random search round the best so far, at shrinking radius, and one guess
                    // anywhere.
                    let (bxs, bys) = ((cur.0 as isize) % w, (cur.0 as isize) / w);
                    let mut radius = radius0;
                    while radius >= 1 {
                        let sx = bxs + rng.below(2 * radius as usize + 1) as isize - radius;
                        let sy = bys + rng.below(2 * radius as usize + 1) as isize - radius;
                        try_s(sx, sy, tx, ty, &mut cur);
                        radius /= 2;
                    }
                    let g = pool[rng.below(pool.len())] as isize;
                    try_s(g % w, g / w, tx, ty, &mut cur);
                    src[k] = cur.0;
                    dist[k] = cur.1;
                }
            }
        },
    );
}

/// Every hole pixel becomes the weighted average of what the patches covering it copy there.
/// Better-matching patches count more (Wexler, Shechtman and Irani 2007). With `sharp`, the
/// pixel comes from the single best-matching patch instead: averaging stochastic texture such as
/// grass or foliage blurs it, so the last pass at full resolution copies without averaging.
fn vote(l: &mut Level, f: &Field, sharp: bool) {
    let (bx0, by0, bx1, by1) = f.bx;
    let bw = f.bw();
    let mut ds: Vec<f32> = f.dist.iter().copied().filter(|d| d.is_finite()).collect();
    if ds.is_empty() {
        return;
    }
    let mid = ds.len() / 2;
    let (_, m, _) = ds.select_nth_unstable_by(mid, |a, b| a.total_cmp(b));
    let m = m.max(1e-5);
    let w = l.w;
    let cur = &l.cur;
    let hole = &l.hole;
    let updated: Vec<(usize, [f32; 3])> = (by0..by1)
        .into_par_iter()
        .flat_map_iter(|y| {
            (bx0..bx1).filter_map(move |x| {
                let i = y * w + x;
                if !hole[i] {
                    return None;
                }
                let (mut s, mut ws) = ([0.0f32; 3], 0.0f32);
                let mut best = (f32::INFINITY, [0.0f32; 3]);
                for dy in -PR..=PR {
                    for dx in -PR..=PR {
                        let (tx, ty) = (x as isize - dx, y as isize - dy);
                        if tx < bx0 as isize || ty < by0 as isize || tx >= bx1 as isize || ty >= by1 as isize {
                            continue;
                        }
                        let k = (ty as usize - by0) * bw + (tx as usize - bx0);
                        let sidx = f.src[k];
                        if sidx == u32::MAX || !f.dist[k].is_finite() {
                            continue;
                        }
                        let (sx, sy) = ((sidx as usize % w) as isize + dx, (sidx as usize / w) as isize + dy);
                        let p = cur[sy as usize * w + sx as usize];
                        if f.dist[k] < best.0 {
                            best = (f.dist[k], p);
                        }
                        let wt = (-f.dist[k] / (2.0 * m)).exp();
                        for c in 0..3 {
                            s[c] += p[c] * wt;
                        }
                        ws += wt;
                    }
                }
                if sharp {
                    // The pixel's own match, where it has one: runs of equal offsets copy whole
                    // stretches of the photo, so clumps and blades keep their shape.
                    let k = (y - by0) * bw + (x - bx0);
                    let sidx = f.src[k];
                    if sidx != u32::MAX {
                        return Some((i, cur[sidx as usize]));
                    }
                    if best.0.is_finite() {
                        return Some((i, best.1));
                    }
                }
                (ws > 1e-12).then(|| (i, [s[0] / ws, s[1] / ws, s[2] / ws]))
            })
        })
        .collect();
    for (i, p) in updated {
        l.cur[i] = p;
        l.enc[i] = encode3(p);
    }
}

/// A field for level `l`: from the coarser level's field when there is one (offsets doubled),
/// otherwise random.
fn init_field(
    l: &Level,
    ok: &[bool],
    pool: &[u32],
    coarse: Option<(&Field, usize)>,
    lambda: f32,
    seed: u32,
) -> Option<Field> {
    let bx = target_box(l)?;
    let (bx0, by0, bx1, by1) = bx;
    let bw = bx1 - bx0;
    let mut rng = Rng::new(seed);
    let mut src = vec![u32::MAX; bw * (by1 - by0)];
    let w = l.w;
    for y in by0..by1 {
        for x in bx0..bx1 {
            if !Field::is_target(l, x, y) {
                continue;
            }
            let mut s = None;
            if let Some((cf, cw)) = coarse {
                let (cx, cy) = (x / 2, y / 2);
                let (cbx0, cby0, cbx1, cby1) = cf.bx;
                if cx >= cbx0 && cy >= cby0 && cx < cbx1 && cy < cby1 {
                    let cs = cf.src[(cy - cby0) * cf.bw() + (cx - cbx0)];
                    if cs != u32::MAX {
                        let (sx, sy) = (2 * (cs as usize % cw) + x % 2, 2 * (cs as usize / cw) + y % 2);
                        if sx < l.w && sy < l.h && ok[sy * w + sx] {
                            s = Some((sy * w + sx) as u32);
                        }
                    }
                }
            }
            src[(y - by0) * bw + (x - bx0)] = s.unwrap_or_else(|| pool[rng.below(pool.len())]);
        }
    }
    let dist = src
        .par_iter()
        .enumerate()
        .map(|(k, &s)| {
            if s == u32::MAX {
                return f32::INFINITY;
            }
            let (tx, ty) = ((bx0 + k % bw) as isize, (by0 + k / bw) as isize);
            patch_distance(l, tx, ty, (s as usize % w) as isize, (s as usize / w) as isize, lambda, f32::INFINITY)
        })
        .collect();
    Some(Field { bx, src, dist })
}

/// Rebuild a fill made at low resolution from the photo's own patches.
///
/// The model's answer (`patch`, already upsampled to the window) is right in its broad layout but
/// soft, and at times it invents a smudge or an object that was never in the photo. Here it is
/// only a guide: on a pyramid from about the model's resolution up to the photo's, PatchMatch
/// (Barnes et al. 2009) finds for every patch of the hole the most alike patch outside it, first
/// alike to the guide and to what surrounds it, then alike to what surrounds it alone, and each
/// hole pixel becomes the weighted vote of the patches covering it (Wexler et al. 2007). Every
/// pixel delivered is a real pixel of this photo, at its full resolution, with its own grain.
/// Works on `patch` in place, inside `hole` only. Returns whether anything was done.
pub fn synthesize(base: &Planes, patch: &mut Planes, hole: &Mask, scale: f32, seed: u32) -> bool {
    let (w, h) = (base.w, base.h);
    if hole.w != w || hole.h != h || patch.w != w || patch.h != h || w < 16 || h < 16 {
        return false;
    }
    if w * h <= MAX_SYNTH_PIXELS {
        return synthesize_whole(base, patch, hole, scale, seed);
    }
    // A large window: full resolution on the hole plus as much surrounding photo as fits,
    // rather than the whole window at half resolution.
    let Some(r) = synthesis_crop(hole) else {
        return synthesize_whole(base, patch, hole, scale, seed);
    };
    let crop = |p: &Planes| {
        let mut out = Planes::new(r.w(), r.h(), p.space);
        for y in r.y0..r.y1 {
            for k in 0..3 {
                let row = &p.c[k][y * w + r.x0..y * w + r.x1];
                out.c[k][(y - r.y0) * r.w()..(y - r.y0 + 1) * r.w()].copy_from_slice(row);
            }
        }
        out
    };
    let (cb, mut cp) = (crop(base), crop(patch));
    let mut ch = Mask { w: r.w(), h: r.h(), v: vec![0.0; r.w() * r.h()] };
    for y in r.y0..r.y1 {
        ch.v[(y - r.y0) * r.w()..(y - r.y0 + 1) * r.w()].copy_from_slice(&hole.v[y * w + r.x0..y * w + r.x1]);
    }
    if !synthesize_whole(&cb, &mut cp, &ch, scale, seed) {
        return false;
    }
    for y in r.y0..r.y1 {
        for k in 0..3 {
            let src = &cp.c[k][(y - r.y0) * r.w()..(y - r.y0 + 1) * r.w()];
            patch.c[k][y * w + r.x0..y * w + r.x1].copy_from_slice(src);
        }
    }
    true
}

/// The part of the window synthesised at full resolution: the hole's bounding box with the
/// widest margin that keeps it under [`MAX_SYNTH_PIXELS`]. None when the hole alone is too big.
fn synthesis_crop(hole: &Mask) -> Option<Rect> {
    let (w, h) = (hole.w, hole.h);
    let (mut x0, mut y0, mut x1, mut y1) = (usize::MAX, usize::MAX, 0, 0);
    for (i, &v) in hole.v.iter().enumerate() {
        if v > HOLE_AT {
            let (x, y) = (i % w, i / w);
            x0 = x0.min(x);
            y0 = y0.min(y);
            x1 = x1.max(x + 1);
            y1 = y1.max(y + 1);
        }
    }
    if x0 == usize::MAX {
        return None;
    }
    // Sources need room on every side; less than this and the fill repeats itself.
    let min_margin = 48usize;
    let mut m = (x1 - x0).max(y1 - y0);
    loop {
        let r = Rect { x0: x0.saturating_sub(m), y0: y0.saturating_sub(m), x1: (x1 + m).min(w), y1: (y1 + m).min(h) };
        if r.w() * r.h() <= MAX_SYNTH_PIXELS {
            return Some(r);
        }
        if m <= min_margin {
            return None;
        }
        m = (m * 9 / 10).max(min_margin);
    }
}

fn synthesize_whole(base: &Planes, patch: &mut Planes, hole: &Mask, scale: f32, seed: u32) -> bool {
    let (w, h) = (base.w, base.h);
    // Levels: the finest one that fits in memory, down to about the model's own resolution.
    let mut finest = 0usize;
    while (w >> finest) * (h >> finest) > MAX_SYNTH_PIXELS {
        finest += 1;
    }
    let mut coarsest = finest;
    while ((1usize << (coarsest + 1)) as f32) <= scale * 1.2
        && (w >> (coarsest + 1)) >= 32
        && (h >> (coarsest + 1)) >= 32
    {
        coarsest += 1;
    }
    let l0 = Level::from_planes(base, patch, hole);
    let mut glin: Vec<[f32; 3]> = (0..w * h).map(|i| [patch.c[0][i], patch.c[1][i], patch.c[2][i]]).collect();
    let mut levels = vec![l0];
    for _ in 0..coarsest {
        let (next, g) = match levels.last() {
            Some(l) => l.halved(&glin),
            None => return false,
        };
        glin = g;
        levels.push(next);
    }
    let mut coarse_field: Option<(Field, usize)> = None;
    for k in (finest..=coarsest).rev() {
        let l = &mut levels[k];
        let ok = sources(l);
        let all: Vec<u32> = (0..l.w * l.h).filter(|&i| ok[i]).map(|i| i as u32).collect();
        if all.len() < 64 {
            return false;
        }
        let stride = (all.len() / 4096).max(1);
        let pool: Vec<u32> = all.iter().step_by(stride).copied().collect();
        // The guide steers only where it is about as sharp as the level.
        let lambda = if k == coarsest { 1.0 } else { 0.0 };
        let iters = if k == coarsest { 5 } else { 3 };
        let lvl_seed = seed.wrapping_add((k as u32).wrapping_mul(7919));
        let Some(mut field) =
            init_field(l, &ok, &pool, coarse_field.as_ref().map(|(f, cw)| (f, *cw)), lambda, lvl_seed)
        else {
            return false;
        };
        if coarse_field.is_some() {
            vote(l, &field, true);
        }
        for it in 0..iters {
            let s = lvl_seed.wrapping_add(it as u32 * 2);
            search(l, &ok, &pool, &mut field, lambda, s);
            search(l, &ok, &pool, &mut field, lambda, s + 1);
            vote(l, &field, k != coarsest);
        }
        coarse_field = Some((field, l.w));
    }
    // Back to the window: the synthesised level, enlarged when the window was too big.
    let l = &levels[finest];
    for y in 0..h {
        for x in 0..w {
            let i = y * w + x;
            if hole.v[i] <= HOLE_AT {
                continue;
            }
            let p = if finest == 0 {
                l.cur[i]
            } else {
                let f = (1usize << finest) as f32;
                let (fx, fy) = (((x as f32 + 0.5) / f - 0.5).max(0.0), ((y as f32 + 0.5) / f - 0.5).max(0.0));
                let (x0, y0) = ((fx as usize).min(l.w - 1), (fy as usize).min(l.h - 1));
                let (x1, y1) = ((x0 + 1).min(l.w - 1), (y0 + 1).min(l.h - 1));
                let (ax, ay) = (fx - x0 as f32, fy - y0 as f32);
                let at = |xx: usize, yy: usize| l.cur[yy * l.w + xx];
                let (p00, p10, p01, p11) = (at(x0, y0), at(x1, y0), at(x0, y1), at(x1, y1));
                std::array::from_fn(|c| {
                    (p00[c] * (1.0 - ax) + p10[c] * ax) * (1.0 - ay) + (p01[c] * (1.0 - ax) + p11[c] * ax) * ay
                })
            };
            for c in 0..3 {
                patch.c[c][i] = p[c].max(0.0);
            }
        }
    }
    finest == 0
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::source::Pixels;

    #[test]
    fn window_is_square_with_context_and_inside_the_frame() {
        let hole = Rect { x0: 900, y0: 100, x1: 1000, y1: 140 };
        let win = window(hole, 1200, 800, 512);
        assert_eq!((win.w(), win.h()), (512, 512));
        assert!(win.x1 <= 1200 && win.y0 == 0);
        let big = window(Rect { x0: 100, y0: 100, x1: 600, y1: 500 }, 1200, 800, 512);
        assert_eq!((big.w(), big.h()), (1100, 800), "clamped to the frame");
    }

    #[test]
    fn blend_changes_only_the_hole() {
        let (w, h) = (300usize, 200usize);
        let data: Vec<u8> = (0..w * h).flat_map(|i| [(60 + (i % w) / 5) as u8, 120, 90]).collect();
        let base = Raster { w, h, px: Pixels::U8 { data: data.clone(), ch: 3 } };
        // A hole in the middle, painted at a quarter of the resolution.
        let painted = Mask::new(
            75,
            50,
            (0..75 * 50)
                .map(|i| if (30..40).contains(&(i % 75)) && (20..30).contains(&(i / 75)) { 1.0 } else { 0.0 })
                .collect(),
        )
        .expect("m");
        let hole_rect = painted.resized(w, h).bbox(0.5).expect("bbox");
        let at = |d: &[u8], x: usize, y: usize| [d[(y * w + x) * 3], d[(y * w + x) * 3 + 1], d[(y * w + x) * 3 + 2]];
        // size 128: the model works at the photo's resolution and its answer is used as is;
        // size 48: it works smaller, and its answer only guides a rebuild from the photo.
        for size in [128usize, 48] {
            let win = window(hole_rect, w, h, size);
            let hole = hole_in_window(&painted, win, w, h);
            let (rgb, m) = model_input(&base, win, &hole, size).expect("input");
            assert_eq!((rgb.len(), m.len()), (size * size * 3, size * size));
            // "Model": paint the hole bright magenta, keep the rest.
            let patch: Vec<f32> = rgb
                .chunks_exact(3)
                .zip(&m)
                .flat_map(|(px, &mv)| if mv > 0.5 { [1.0, 0.0, 1.0] } else { [px[0], px[1], px[2]] })
                .collect();
            let (out, _) = blend(&base, win, &patch, size, &hole, 1).expect("blend");
            let Pixels::U8 { data: o, .. } = &out.px else { panic!() };
            assert_eq!(at(o, 5, 5), at(&data, 5, 5), "far away: untouched");
            assert_eq!(at(o, 290, 190), at(&data, 290, 190));
            let c = at(o, 140, 100);
            if size == 128 {
                assert!(c[0] > 200 && c[1] < 80, "hole filled from the patch: {c:?}");
            } else {
                assert!(c[1] > 100 && c[0] < 140, "invented colour replaced by the photo's own: {c:?}");
            }
        }
    }

    #[test]
    fn a_large_window_is_synthesised_on_a_full_resolution_crop() {
        let (w, h) = (3600usize, 2900usize);
        let (hx0, hy0, hx1, hy1) = (900usize, 1600usize, 2600usize, 2100usize);
        let v = (0..w * h)
            .map(|i| if (hx0..hx1).contains(&(i % w)) && (hy0..hy1).contains(&(i / w)) { 1.0 } else { 0.0 })
            .collect();
        let r = synthesis_crop(&Mask { w, h, v }).expect("crop");
        assert!(r.w() * r.h() <= MAX_SYNTH_PIXELS, "{r:?}");
        assert!(r.x0 + 48 <= hx0 && r.y0 + 48 <= hy0 && r.x1 >= hx1 + 48 && r.y1 >= hy1 + 48, "margin: {r:?}");
        // A hole too big for any crop goes back to the half-resolution path.
        assert!(synthesis_crop(&Mask { w, h, v: vec![1.0; w * h] }).is_none());
    }

    #[test]
    fn synthesis_copies_real_pixels_and_keeps_texture() {
        let (w, h) = (128usize, 128usize);
        // A textured "photo": hashed noise around a mid grey.
        let tex = |x: usize, y: usize| {
            let mut v = (x as u32).wrapping_mul(73_856_093) ^ (y as u32).wrapping_mul(19_349_663);
            v ^= v >> 13;
            v = v.wrapping_mul(0x5bd1_e995);
            v ^= v >> 15;
            0.18 + 0.12 * ((v % 1000) as f32 / 1000.0)
        };
        let mut base = Planes::new(w, h, Space::LinearRgb);
        for y in 0..h {
            for x in 0..w {
                for (k, c) in base.c.iter_mut().enumerate() {
                    c[y * w + x] = tex(x, y) * (0.9 + 0.1 * k as f32);
                }
            }
        }
        let hole = Mask::new(
            w,
            h,
            (0..w * h)
                .map(|i| if (48..80).contains(&(i % w)) && (48..80).contains(&(i / w)) { 1.0 } else { 0.0 })
                .collect(),
        )
        .expect("mask");
        // The "model" answered a flat colour (as a low-resolution fill would look).
        let mut patch = base.clone();
        for i in 0..w * h {
            if hole.v[i] > 0.5 {
                for (k, c) in patch.c.iter_mut().enumerate() {
                    c[i] = 0.24 * (0.9 + 0.1 * k as f32);
                }
            }
        }
        assert!(synthesize(&base, &mut patch, &hole, 4.0, 7));
        let known: Vec<[f32; 3]> =
            (0..w * h).filter(|&i| hole.v[i] < 0.5).map(|i| [base.c[0][i], base.c[1][i], base.c[2][i]]).collect();
        let (mut sum, mut sum2, mut n) = (0.0f64, 0.0f64, 0.0f64);
        for i in (0..w * h).filter(|&i| hole.v[i] > 0.5) {
            let p = [patch.c[0][i], patch.c[1][i], patch.c[2][i]];
            assert!(
                known
                    .iter()
                    .any(|q| (q[0] - p[0]).abs() < 1e-6 && (q[1] - p[1]).abs() < 1e-6 && (q[2] - p[2]).abs() < 1e-6),
                "pixel {i} is not a pixel of the photo"
            );
            sum += p[0] as f64;
            sum2 += (p[0] * p[0]) as f64;
            n += 1.0;
        }
        let sd = (sum2 / n - (sum / n).powi(2)).sqrt();
        // Uniform noise of width 0.12 has a standard deviation of about 0.035.
        assert!(sd > 0.025, "texture kept: sd {sd}");
        // Outside the hole nothing changed.
        assert!((0..w * h).filter(|&i| hole.v[i] < 0.5).all(|i| patch.c[1][i] == base.c[1][i]));
    }
}
