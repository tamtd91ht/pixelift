//! Soft masks: the subject matte a model returns, the region a person paints, and the steps that
//! turn a coarse model answer into a clean edge at the photo's own resolution.
//!
//! A [`Mask`] is one plane of 0–1 values (1 = selected). Matting models see a small square copy
//! of the photo; [`square_input`] makes that copy and [`refine_alpha`] brings the answer back,
//! letting the photo's own edges (hair, fabric) decide the fine detail.

use rayon::prelude::*;

use crate::color::{Planes, encode_srgb, luminance, smoothstep};
use crate::error::{Error, Result};
use crate::filters;
use crate::source::{Pixels, Raster};

/// A rectangle in pixels: `x0..x1` × `y0..y1`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rect {
    pub x0: usize,
    pub y0: usize,
    pub x1: usize,
    pub y1: usize,
}

impl Rect {
    pub fn full(w: usize, h: usize) -> Rect {
        Rect { x0: 0, y0: 0, x1: w, y1: h }
    }
    pub fn w(&self) -> usize {
        self.x1 - self.x0
    }
    pub fn h(&self) -> usize {
        self.y1 - self.y0
    }
    pub fn is_empty(&self) -> bool {
        self.x1 <= self.x0 || self.y1 <= self.y0
    }
    /// From fractions of a `w`×`h` frame (`[x0, y0, x1, y1]`, any order), clamped to the frame.
    pub fn from_fractions(f: [f32; 4], w: usize, h: usize) -> Rect {
        let c = |v: f32| if v.is_finite() { v.clamp(0.0, 1.0) } else { 0.0 };
        let (ax, bx) = (c(f[0]).min(c(f[2])), c(f[0]).max(c(f[2])));
        let (ay, by) = (c(f[1]).min(c(f[3])), c(f[1]).max(c(f[3])));
        let px = |v: f32, n: usize| ((v * n as f32).round() as usize).min(n);
        Rect { x0: px(ax, w), y0: px(ay, h), x1: px(bx, w), y1: px(by, h) }
    }
    /// Grown by `frac` of its own size on every side (at least `min_px`), clamped to the frame.
    pub fn grown(&self, frac: f32, min_px: usize, w: usize, h: usize) -> Rect {
        let gx = ((self.w() as f32 * frac) as usize).max(min_px);
        let gy = ((self.h() as f32 * frac) as usize).max(min_px);
        Rect {
            x0: self.x0.saturating_sub(gx),
            y0: self.y0.saturating_sub(gy),
            x1: (self.x1 + gx).min(w),
            y1: (self.y1 + gy).min(h),
        }
    }
}

/// One plane of 0–1 values; 1 means selected.
#[derive(Clone, Debug)]
pub struct Mask {
    pub w: usize,
    pub h: usize,
    pub v: Vec<f32>,
}

impl Mask {
    pub fn new(w: usize, h: usize, v: Vec<f32>) -> Result<Mask> {
        if w == 0 || h == 0 || v.len() != w * h {
            return Err(Error::Invalid(format!("mặt nạ {w}×{h} không khớp {} giá trị", v.len())));
        }
        Ok(Mask { w, h, v })
    }

    pub fn filled(w: usize, h: usize, value: f32) -> Mask {
        Mask { w, h, v: vec![value; w * h] }
    }

    /// A painted mask image: brightness (times alpha, if any) is the selection.
    pub fn from_raster(r: &Raster) -> Mask {
        let (p, a) = r.region(0, r.h);
        let v = (0..r.w * r.h)
            .into_par_iter()
            .map(|i| encode_srgb(luminance(p.c[0][i], p.c[1][i], p.c[2][i])) * a.as_ref().map_or(1.0, |a| a[i]))
            .collect();
        Mask { w: r.w, h: r.h, v }
    }

    /// Bilinear sample at fractions of the frame (pixel centres at `(i + 0.5) / n`).
    pub fn sample(&self, u: f32, v: f32) -> f32 {
        let x = (u * self.w as f32 - 0.5).clamp(0.0, (self.w - 1) as f32);
        let y = (v * self.h as f32 - 0.5).clamp(0.0, (self.h - 1) as f32);
        let (x0, y0) = (x as usize, y as usize);
        let (x1, y1) = ((x0 + 1).min(self.w - 1), (y0 + 1).min(self.h - 1));
        let (fx, fy) = (x - x0 as f32, y - y0 as f32);
        let m = &self.v;
        let top = m[y0 * self.w + x0] * (1.0 - fx) + m[y0 * self.w + x1] * fx;
        let bot = m[y1 * self.w + x0] * (1.0 - fx) + m[y1 * self.w + x1] * fx;
        top * (1.0 - fy) + bot * fy
    }

    /// Resampled to `w`×`h`: box average when shrinking (no aliasing), bilinear when growing.
    pub fn resized(&self, w: usize, h: usize) -> Mask {
        if w == self.w && h == self.h {
            return self.clone();
        }
        let src = if self.w >= 2 * w && self.h >= 2 * h {
            let r = ((self.w / w).min(self.h / h) / 2).max(1);
            Mask { w: self.w, h: self.h, v: filters::box_mean(&self.v, self.w, self.h, r) }
        } else {
            self.clone()
        };
        let v = (0..w * h)
            .into_par_iter()
            .map(|i| src.sample(((i % w) as f32 + 0.5) / w as f32, ((i / w) as f32 + 0.5) / h as f32))
            .collect();
        Mask { w, h, v }
    }

    /// The part inside `r`, as its own mask.
    pub fn crop(&self, r: Rect) -> Mask {
        let mut v = Vec::with_capacity(r.w() * r.h());
        for y in r.y0..r.y1 {
            v.extend_from_slice(&self.v[y * self.w + r.x0..y * self.w + r.x1]);
        }
        Mask { w: r.w(), h: r.h(), v }
    }

    /// Smallest rectangle holding every value above `thr`.
    pub fn bbox(&self, thr: f32) -> Option<Rect> {
        let (mut x0, mut y0, mut x1, mut y1) = (usize::MAX, usize::MAX, 0usize, 0usize);
        for y in 0..self.h {
            let row = &self.v[y * self.w..(y + 1) * self.w];
            if let Some(first) = row.iter().position(|&v| v > thr) {
                let last = row.iter().rposition(|&v| v > thr).unwrap_or(first);
                x0 = x0.min(first);
                x1 = x1.max(last + 1);
                y0 = y0.min(y);
                y1 = y + 1;
            }
        }
        (x0 != usize::MAX).then_some(Rect { x0, y0, x1, y1 })
    }

    /// Grown by `r` pixels: anything within `r` of a value above 0.5 becomes 1.
    pub fn dilated(&self, r: usize) -> Mask {
        if r == 0 {
            return self.clone();
        }
        let hard: Vec<f32> = self.v.iter().map(|&v| if v > 0.5 { 1.0 } else { 0.0 }).collect();
        let spread = filters::box_mean(&hard, self.w, self.h, r);
        let floor = 0.5 / ((2 * r + 1) * (2 * r + 1)) as f32;
        let v = spread.iter().zip(&self.v).map(|(&s, &o)| if s > floor { 1.0 } else { o }).collect();
        Mask { w: self.w, h: self.h, v }
    }

    /// Softened edge (Gaussian of the given sigma, in pixels).
    pub fn feathered(&self, sigma: f32) -> Mask {
        Mask { w: self.w, h: self.h, v: filters::gaussian(&self.v, self.w, self.h, sigma) }
    }

    /// Share of the frame above 0.5, 0–1.
    pub fn coverage(&self) -> f32 {
        self.v.iter().filter(|&&v| v > 0.5).count() as f32 / self.v.len().max(1) as f32
    }

    /// Keep only the connected region (values above 0.5) with the largest area, plus every soft
    /// value touching it. Removes stray specks a model sometimes marks far from the subject.
    pub fn largest_region(&self) -> Mask {
        let (w, h) = (self.w, self.h);
        let mut label = vec![0u32; w * h];
        let (mut best, mut best_n, mut next) = (0u32, 0usize, 1u32);
        let mut stack = Vec::new();
        for start in 0..w * h {
            if self.v[start] <= 0.5 || label[start] != 0 {
                continue;
            }
            let mut n = 0usize;
            label[start] = next;
            stack.push(start);
            while let Some(i) = stack.pop() {
                n += 1;
                let (x, y) = (i % w, i / w);
                let mut visit = |j: usize| {
                    if self.v[j] > 0.5 && label[j] == 0 {
                        label[j] = next;
                        stack.push(j);
                    }
                };
                if x > 0 {
                    visit(i - 1);
                }
                if x + 1 < w {
                    visit(i + 1);
                }
                if y > 0 {
                    visit(i - w);
                }
                if y + 1 < h {
                    visit(i + w);
                }
            }
            if n > best_n {
                (best, best_n) = (next, n);
            }
            next += 1;
        }
        if best == 0 {
            return self.clone();
        }
        // Soft edge values belong to the kept region when a kept pixel is near.
        let kept: Vec<f32> = label.iter().map(|&l| if l == best { 1.0 } else { 0.0 }).collect();
        let near = filters::box_mean(&kept, w, h, 3);
        let v = self
            .v
            .iter()
            .zip(&label)
            .zip(&near)
            .map(|((&v, &l), &n)| if l == best || (l == 0 && n > 0.0) { v } else { 0.0 })
            .collect();
        Mask { w, h, v }
    }
}

/// Grow an object mask (frame-covering, any resolution) to take in the shadow the object casts,
/// so removing the object removes its shadow too.
///
/// A pixel joins when it lies near the object's lower half, is clearly darker than the ground
/// around it (lightness under 85% of the local level, measured with the object left out), keeps
/// roughly the ground's hue, and connects to the object through other such pixels.
pub fn with_cast_shadow(src: &Raster, object: &Mask) -> Result<Mask> {
    let (w, h) = (object.w, object.h);
    let Some(bb) = object.bbox(0.5) else { return Ok(object.clone()) };
    let small = src.resized(w, h)?;
    let (p, _) = small.region(0, h);
    let lab: Vec<(f32, f32, f32)> = (0..w * h)
        .map(|i| crate::color::linear_to_oklab(p.c[0][i].max(0.0), p.c[1][i].max(0.0), p.c[2][i].max(0.0)))
        .collect();
    // Local ground level and colour, with the object (and a margin) left out.
    let r = ((bb.h().max(bb.w()) as f32) * 0.35).max(4.0) as usize;
    let keep: Vec<f32> = object.dilated(2).v.iter().map(|&v| if v > 0.5 { 0.0 } else { 1.0 }).collect();
    let den = filters::box_mean(&keep, w, h, r);
    let avg = |f: &dyn Fn(usize) -> f32| -> Vec<f32> {
        let v: Vec<f32> = (0..w * h).map(|i| f(i) * keep[i]).collect();
        filters::box_mean(&v, w, h, r).iter().zip(&den).map(|(&n, &d)| if d > 1e-3 { n / d } else { 0.0 }).collect()
    };
    let (l_bg, a_bg, b_bg) = (avg(&|i| lab[i].0), avg(&|i| lab[i].1), avg(&|i| lab[i].2));
    // Where a shadow may be: from the object's middle down to a third of its height below it,
    // and half its width to either side.
    let (zx0, zx1) = (bb.x0.saturating_sub(bb.w() / 2), (bb.x1 + bb.w() / 2).min(w));
    let (zy0, zy1) = ((bb.y0 + bb.y1) / 2, (bb.y1 + bb.h() / 3 + 2).min(h));
    let candidate: Vec<bool> = (0..w * h)
        .map(|i| {
            let (x, y) = (i % w, i / w);
            if x < zx0 || x >= zx1 || y < zy0 || y >= zy1 || object.v[i] > 0.5 || l_bg[i] <= 0.0 {
                return false;
            }
            let (l, a, b) = lab[i];
            l < 0.85 * l_bg[i] && l > 0.25 * l_bg[i] && ((a - a_bg[i]).powi(2) + (b - b_bg[i]).powi(2)).sqrt() < 0.05
        })
        .collect();
    // Keep only candidates connected to the object, nearest first (breadth-first from its
    // edge), and no more of them than the object covers: a long dark band that merely touches
    // the object (the shadow of a rail, the edge of a sandpit) is not its shadow.
    let mut out = object.clone();
    let mut queue: std::collections::VecDeque<usize> = (0..w * h).filter(|&i| object.v[i] > 0.5).collect();
    let mut budget = queue.len();
    let mut seen = vec![false; w * h];
    while let Some(i) = queue.pop_front() {
        if budget == 0 {
            break;
        }
        let (x, y) = (i % w, i / w);
        let mut push = |j: usize| {
            if budget > 0 && !seen[j] && candidate[j] {
                seen[j] = true;
                out.v[j] = 1.0;
                budget -= 1;
                queue.push_back(j);
            }
        };
        if x > 0 {
            push(i - 1);
        }
        if x + 1 < w {
            push(i + 1);
        }
        if y > 0 {
            push(i - w);
        }
        if y + 1 < h {
            push(i + w);
        }
    }
    // Shadow edges are soft: close small gaps so the fill covers the penumbra.
    Ok(out.dilated(((w.max(h) as f32) * 0.002).ceil() as usize))
}

/// Leave out of `m` (a matte of `rect`) the thin structures that run straight through the
/// margin between `rect` and the box the person drew (`bbox`, inside `rect`): a pole or a rail
/// crossing the box belongs to something larger than what was pointed at, and removing its
/// part inside the box would leave it hanging in the air. Something only slightly larger than
/// the box (a head of hair over its top edge) does not reach across the margin and is kept.
pub fn drop_through_structures(m: &mut Mask, rect: Rect, bbox: Rect) {
    if m.w != rect.w() || m.h != rect.h() {
        return;
    }
    let (bx0, by0) = (bbox.x0.saturating_sub(rect.x0), bbox.y0.saturating_sub(rect.y0));
    let (bx1, by1) = ((bbox.x1 - rect.x0.min(bbox.x1)).min(m.w), (bbox.y1 - rect.y0.min(bbox.y1)).min(m.h));
    if bx1 <= bx0 || by1 <= by0 {
        return;
    }
    let at = |x: usize, y: usize| m.v[y * m.w + x] > 0.5;
    // Fraction of a margin line that must be solid to count as passing through.
    let solid = |n: usize, hits: usize| n >= 3 && hits * 10 >= n * 9;
    let runs = |flags: &[bool]| -> Vec<(usize, usize)> {
        let mut out = Vec::new();
        let mut start = None;
        for (i, &f) in flags.iter().chain(std::iter::once(&false)).enumerate() {
            match (f, start) {
                (true, None) => start = Some(i),
                (false, Some(s)) => {
                    out.push((s, i));
                    start = None;
                }
                _ => {}
            }
        }
        out
    };
    let mut drop = vec![false; m.w * m.h];
    let pad = 2usize;
    // Top and bottom margins: columns solid all the way across.
    for (y0, y1) in [(0, by0), (by1, m.h)] {
        let flags: Vec<bool> = (bx0..bx1).map(|x| solid(y1 - y0, (y0..y1).filter(|&y| at(x, y)).count())).collect();
        for (a, b) in runs(&flags) {
            if (b - a) * 4 > bx1 - bx0 {
                continue;
            }
            for x in (bx0 + a).saturating_sub(pad)..(bx0 + b + pad).min(m.w) {
                for y in by0..by1 {
                    drop[y * m.w + x] = true;
                }
            }
        }
    }
    // Left and right margins: rows solid all the way across.
    for (x0, x1) in [(0, bx0), (bx1, m.w)] {
        let flags: Vec<bool> = (by0..by1).map(|y| solid(x1 - x0, (x0..x1).filter(|&x| at(x, y)).count())).collect();
        for (a, b) in runs(&flags) {
            if (b - a) * 4 > by1 - by0 {
                continue;
            }
            for y in (by0 + a).saturating_sub(pad)..(by0 + b + pad).min(m.h) {
                for x in bx0..bx1 {
                    drop[y * m.w + x] = true;
                }
            }
        }
    }
    for (v, d) in m.v.iter_mut().zip(drop) {
        if d {
            *v = 0.0;
        }
    }
}

/// Linear planes of `r` as a raster (for resampling with the engine's filters).
pub fn planes_raster(p: Planes, alpha: Option<Vec<f32>>) -> Raster {
    Raster { w: p.w, h: p.h, px: Pixels::Lin { planes: p, alpha } }
}

/// The part of `src` inside `rect`, squeezed to `size`×`size`, as sRGB-encoded RGB values 0–1,
/// interleaved row by row (HWC). Model-specific normalisation happens next to the model.
pub fn square_input(src: &Raster, rect: Rect, size: usize) -> Result<Vec<f32>> {
    if rect.is_empty() || size == 0 {
        return Err(Error::Invalid("vùng cần tách rỗng".into()));
    }
    let (p, _) = src.rect(rect.x0, rect.y0, rect.x1, rect.y1);
    let small = planes_raster(p, None).resized(size, size)?;
    let (q, _) = small.region(0, size);
    Ok((0..size * size)
        .flat_map(|i| [encode_srgb(q.c[0][i]), encode_srgb(q.c[1][i]), encode_srgb(q.c[2][i])])
        .collect())
}

/// Longest edge at which edges are refined; larger crops are refined here and then enlarged.
const REFINE_LONG_EDGE: usize = 2048;

/// Bring a model's coarse matte back to the photo inside `rect`.
///
/// The coarse answer is enlarged and then, only in the uncertain band along its edge, replaced
/// by a guided filter of itself on the photo's lightness, so strands of hair and soft fabric
/// follow the real picture. Confident areas keep the model's answer. Returns a mask the size of
/// `rect`.
pub fn refine_alpha(src: &Raster, rect: Rect, coarse: &Mask) -> Result<Mask> {
    if rect.is_empty() {
        return Err(Error::Invalid("vùng cần tách rỗng".into()));
    }
    let long = rect.w().max(rect.h());
    let s = (REFINE_LONG_EDGE as f32 / long as f32).min(1.0);
    let ww = ((rect.w() as f32 * s).round() as usize).max(1);
    let wh = ((rect.h() as f32 * s).round() as usize).max(1);
    let (p, _) = src.rect(rect.x0, rect.y0, rect.x1, rect.y1);
    let work = planes_raster(p, None).resized(ww, wh)?;
    let (q, _) = work.region(0, wh);
    let guide: Vec<f32> =
        (0..ww * wh).into_par_iter().map(|i| encode_srgb(luminance(q.c[0][i], q.c[1][i], q.c[2][i]))).collect();
    let c = coarse.resized(ww, wh);
    let r = ((ww.max(wh) as f32 * 0.006) as usize).max(2);
    let guided = filters::guided(&guide, &c.v, ww, wh, r, 2e-4);
    let blurred = filters::gaussian(&c.v, ww, wh, r as f32);
    let v: Vec<f32> = (0..ww * wh)
        .into_par_iter()
        .map(|i| {
            let uncertain = (1.0 - (2.0 * blurred[i] - 1.0).abs()).clamp(0.0, 1.0);
            let t = (uncertain * 2.0).min(1.0);
            let a = c.v[i] * (1.0 - t) + guided[i].clamp(0.0, 1.0) * t;
            // Pull nearly-certain values to exactly 0 or 1 so flat areas carry no faint haze.
            smoothstep(0.03, 0.97, a)
        })
        .collect();
    Ok(Mask { w: ww, h: wh, v }.resized(rect.w(), rect.h()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn raster(w: usize, h: usize, f: impl Fn(usize, usize) -> [u8; 3]) -> Raster {
        let data = (0..w * h).flat_map(|i| f(i % w, i / w)).collect();
        Raster { w, h, px: Pixels::U8 { data, ch: 3 } }
    }

    #[test]
    fn rect_from_fractions_is_ordered_and_clamped() {
        let r = Rect::from_fractions([0.8, 1.2, 0.2, -0.1], 100, 50);
        assert_eq!(r, Rect { x0: 20, y0: 0, x1: 80, y1: 50 });
        let g = Rect { x0: 10, y0: 10, x1: 20, y1: 20 }.grown(0.5, 1, 22, 100);
        assert_eq!(g, Rect { x0: 5, y0: 5, x1: 22, y1: 25 });
    }

    #[test]
    fn bbox_dilate_and_largest_region() {
        let (w, h) = (40usize, 30usize);
        let mut v = vec![0.0f32; w * h];
        for y in 10..20 {
            for x in 5..15 {
                v[y * w + x] = 1.0;
            }
        }
        v[2 * w + 35] = 1.0; // a speck
        let m = Mask::new(w, h, v).expect("mask");
        assert_eq!(m.bbox(0.5), Some(Rect { x0: 5, y0: 2, x1: 36, y1: 20 }));
        let only = m.largest_region();
        assert_eq!(only.bbox(0.5), Some(Rect { x0: 5, y0: 10, x1: 15, y1: 20 }));
        let d = only.dilated(2);
        assert_eq!(d.bbox(0.5), Some(Rect { x0: 3, y0: 8, x1: 17, y1: 22 }));
        assert!(Mask::filled(4, 4, 0.0).bbox(0.5).is_none());
    }

    #[test]
    fn resize_keeps_coverage() {
        let (w, h) = (64usize, 64usize);
        let v = (0..w * h).map(|i| if i % w < 32 { 1.0 } else { 0.0 }).collect();
        let m = Mask::new(w, h, v).expect("mask");
        for (tw, th) in [(16, 16), (200, 120)] {
            let r = m.resized(tw, th);
            assert!((r.coverage() - 0.5).abs() < 0.05, "{tw}x{th}: {}", r.coverage());
        }
    }

    #[test]
    fn square_input_is_srgb_hwc() {
        let r = raster(30, 20, |_, _| [255, 128, 0]);
        let v = square_input(&r, Rect::full(30, 20), 8).expect("input");
        assert_eq!(v.len(), 8 * 8 * 3);
        assert!((v[0] - 1.0).abs() < 0.01 && (v[1] - 128.0 / 255.0).abs() < 0.01 && v[2].abs() < 0.01);
    }

    #[test]
    fn refine_snaps_a_blurry_matte_to_the_photo_edge() {
        // A bright square on a dark ground; the "model" answer is a blurred, offset square.
        let (w, h) = (120usize, 120usize);
        let img = raster(w, h, |x, y| if (40..80).contains(&x) && (40..80).contains(&y) { [230; 3] } else { [20; 3] });
        let coarse_v: Vec<f32> = (0..32 * 32)
            .map(|i| {
                let (x, y) = (i % 32, i / 32);
                if (11..22).contains(&x) && (11..22).contains(&y) { 1.0 } else { 0.0 }
            })
            .collect();
        let coarse = Mask::new(32, 32, coarse_v).expect("coarse").feathered(1.5);
        let a = refine_alpha(&img, Rect::full(w, h), &coarse).expect("refine");
        assert_eq!((a.w, a.h), (w, h));
        assert!(a.v[60 * w + 60] > 0.99, "inside");
        assert!(a.v[10 * w + 10] < 0.01, "far outside");
        assert!(a.v.iter().all(|v| v.is_finite() && (0.0..=1.0).contains(v)));
    }

    #[test]
    fn a_pole_through_the_box_is_kept_and_the_object_removed() {
        // 100×100 rect, box 20..80. A bench (blob) in the box, a pole (x 48..52) crossing the
        // whole rect top to bottom, and a head of hair over the box's top edge by 4 px.
        let rect = Rect { x0: 0, y0: 0, x1: 100, y1: 100 };
        let bbox = Rect { x0: 20, y0: 20, x1: 80, y1: 80 };
        let v = (0..100 * 100)
            .map(|i| {
                let (x, y) = (i % 100, i / 100);
                let bench = (25..75).contains(&x) && (55..70).contains(&y);
                let pole = (48..52).contains(&x);
                let hair = (30..40).contains(&x) && (16..30).contains(&y);
                if bench || pole || hair { 1.0 } else { 0.0 }
            })
            .collect();
        let mut m = Mask::new(100, 100, v).expect("m");
        drop_through_structures(&mut m, rect, bbox);
        let at = |x: usize, y: usize| m.v[y * 100 + x];
        assert_eq!(at(50, 60), 0.0, "the pole stays (not part of the object)");
        assert_eq!(at(30, 60), 1.0, "the bench is still the object");
        assert_eq!(at(35, 25), 1.0, "hair just over the edge is still the object");
    }
}
