//! Putting a cut-out subject into a photograph so it looks like it was there, and the other
//! edits built on a subject matte: a new background, a blurred background, a transparent one.
//!
//! What makes a pasted subject read as real, in the order applied: edge colours freed of the old
//! background ([`Cutout::extract`]); size and position on the ground ([`Placement`]); light level,
//! colour and contrast drawn toward the scene; the same softness and grain as the photo; a contact
//! shadow where it stands and a cast shadow away from the light; and a little of the scene's light
//! wrapping round its edges. All of it in linear light, and only the pixels near the subject are
//! touched; every other pixel of the photo stays exactly as it was.

use rayon::prelude::*;
use serde::{Deserialize, Serialize};

use crate::analyze::noise_floor;
use crate::color::{Planes, Space, linear_to_oklab, oklab_to_linear, smoothstep};
use crate::error::{Error, Result};
use crate::filters;
use crate::matte::{Mask, Rect, planes_raster};
use crate::ops;
use crate::source::Raster;

/// A subject lifted out of a photo: linear colour with the old background removed from its edge
/// pixels, and its matte.
#[derive(Clone)]
pub struct Cutout {
    pub rgb: Planes,
    pub alpha: Vec<f32>,
}

impl Cutout {
    pub fn w(&self) -> usize {
        self.rgb.w
    }
    pub fn h(&self) -> usize {
        self.rgb.h
    }

    /// Cut the subject out of `src`. `alpha` covers `rect` of `src`.
    ///
    /// Semi-transparent edge pixels (hair, motion blur) are a mix of subject and old background.
    /// The background colour there is estimated from nearby background pixels and taken out,
    /// so the edge does not carry a halo of the old scene into the new one.
    pub fn extract(src: &Raster, rect: Rect, alpha: &Mask) -> Result<Cutout> {
        if alpha.w != rect.w() || alpha.h != rect.h() {
            return Err(Error::Invalid("mặt nạ không khớp vùng cắt".into()));
        }
        let tight = alpha
            .bbox(0.02)
            .ok_or_else(|| Error::Invalid("không tìm thấy chủ thể trong vùng đã chọn".into()))?
            .grown(0.0, 2, rect.w(), rect.h());
        let a = alpha.crop(tight);
        let (mut p, _) = src.rect(rect.x0 + tight.x0, rect.y0 + tight.y0, rect.x0 + tight.x1, rect.y0 + tight.y1);
        let (w, h) = (p.w, p.h);
        let sigma = (w.max(h) as f32 * 0.012).max(2.0);
        let bg_w: Vec<f32> = a.v.iter().map(|&v| (1.0 - v).max(0.0)).collect();
        let den = filters::gaussian(&bg_w, w, h, sigma);
        for c in p.c.iter_mut() {
            let weighted: Vec<f32> = c.iter().zip(&bg_w).map(|(&v, &k)| v * k).collect();
            let num = filters::gaussian(&weighted, w, h, sigma);
            c.par_iter_mut().enumerate().for_each(|(i, v)| {
                let al = a.v[i];
                if al >= 0.98 || al <= 0.01 || den[i] < 1e-3 {
                    return;
                }
                let bg = num[i] / den[i];
                let fg = ((*v - (1.0 - al) * bg) / al.max(0.05)).clamp(0.0, 4.0);
                let t = 1.0 - smoothstep(0.6, 0.98, al);
                *v += (fg - *v) * t;
            });
        }
        Ok(Cutout { rgb: p, alpha: a.v })
    }
}

/// Where and how a cut-out subject goes into the photo. Fractions are of the photo's size.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Placement {
    /// Horizontal centre of the subject, fraction of the photo width.
    pub x: f32,
    /// Where the subject's lowest point (feet, base) stands, fraction of the photo height.
    pub foot_y: f32,
    /// Subject height, fraction of the photo height.
    pub height: f32,
    /// Mirror the subject left to right.
    pub flip: bool,
    /// Where the light comes from: -1 from the left, 0 from the front or above, 1 from the right.
    pub light_x: f32,
    /// Strength of the cast shadow, 0–1 (0 for overcast or soft indoor light).
    pub shadow: f32,
    /// How far light level, colour and contrast are drawn toward the scene, 0–1.
    pub harmonize: f32,
    /// Exposure change for the subject, in EV.
    pub ev: f32,
    /// Colour temperature change for the subject, -1 (cooler) to 1 (warmer).
    pub warmth: f32,
}

impl Default for Placement {
    fn default() -> Self {
        Placement {
            x: 0.5,
            foot_y: 0.95,
            height: 0.6,
            flip: false,
            light_x: 0.0,
            shadow: 0.4,
            harmonize: 0.6,
            ev: 0.0,
            warmth: 0.0,
        }
    }
}

impl Placement {
    /// Values clamped to their ranges; non-numbers fall back to the default.
    pub fn canonical(self) -> Placement {
        let d = Placement::default();
        let f = |v: f32, lo: f32, hi: f32, def: f32| if v.is_finite() { v.clamp(lo, hi) } else { def };
        Placement {
            x: f(self.x, -0.5, 1.5, d.x),
            foot_y: f(self.foot_y, 0.0, 1.5, d.foot_y),
            height: f(self.height, 0.02, 3.0, d.height),
            flip: self.flip,
            light_x: f(self.light_x, -1.0, 1.0, d.light_x),
            shadow: f(self.shadow, 0.0, 1.0, d.shadow),
            harmonize: f(self.harmonize, 0.0, 1.0, d.harmonize),
            ev: f(self.ev, -2.0, 2.0, d.ev),
            warmth: f(self.warmth, -1.0, 1.0, d.warmth),
        }
    }
}

pub struct Placed {
    pub raster: Raster,
    /// The subject's box in the photo (clipped to the frame).
    pub rect: Rect,
    pub note: String,
}

/// Mean and standard deviation of Oklab L, a, b, weighted.
fn oklab_stats(p: &Planes, weight: impl Fn(usize) -> f32) -> ([f32; 3], f32) {
    let (mut s, mut sl2, mut n) = ([0.0f64; 3], 0.0f64, 0.0f64);
    for i in 0..p.len() {
        let wgt = weight(i) as f64;
        if wgt <= 0.0 {
            continue;
        }
        let (l, a, b) = linear_to_oklab(p.c[0][i].max(0.0), p.c[1][i].max(0.0), p.c[2][i].max(0.0));
        s[0] += l as f64 * wgt;
        s[1] += a as f64 * wgt;
        s[2] += b as f64 * wgt;
        sl2 += (l * l) as f64 * wgt;
        n += wgt;
    }
    if n <= 0.0 {
        return ([0.5, 0.0, 0.0], 0.1);
    }
    let m = [(s[0] / n) as f32, (s[1] / n) as f32, (s[2] / n) as f32];
    let var = (sl2 / n - (s[0] / n) * (s[0] / n)).max(0.0);
    (m, var.sqrt() as f32)
}

fn lightness(p: &Planes) -> Vec<f32> {
    (0..p.len())
        .into_par_iter()
        .map(|i| linear_to_oklab(p.c[0][i].max(0.0), p.c[1][i].max(0.0), p.c[2][i].max(0.0)).0)
        .collect()
}

/// Mean absolute high-frequency detail of `l` where `weight` is set.
fn detail(l: &[f32], w: usize, h: usize, weight: impl Fn(usize) -> bool) -> f32 {
    let soft = filters::gaussian(l, w, h, 1.0);
    let (mut s, mut n) = (0.0f64, 0usize);
    for i in 0..l.len() {
        if weight(i) {
            s += (l[i] - soft[i]).abs() as f64;
            n += 1;
        }
    }
    if n == 0 { 0.0 } else { (s / n as f64) as f32 }
}

/// Blur colour (weighted by alpha, so the transparent surround does not bleed in) and alpha.
fn soften(rgb: &mut Planes, alpha: &mut Vec<f32>, sigma: f32) {
    let (w, h) = (rgb.w, rgb.h);
    let den = filters::gaussian(alpha, w, h, sigma);
    for c in rgb.c.iter_mut() {
        let pre: Vec<f32> = c.iter().zip(alpha.iter()).map(|(&v, &a)| v * a).collect();
        let num = filters::gaussian(&pre, w, h, sigma);
        for i in 0..c.len() {
            if den[i] > 1e-3 {
                c[i] = num[i] / den[i];
            }
        }
    }
    *alpha = filters::gaussian(alpha, w, h, sigma * 0.7);
}

/// Bring the subject's light, colour and contrast toward the scene's, plus the explicit
/// exposure and warmth changes. Works in Oklab; the shifts are partial and capped, so a person
/// keeps their own skin tone while taking on the scene's light.
fn harmonize(rgb: &mut Planes, alpha: &[f32], scene: ([f32; 3], f32), p: &Placement) -> String {
    let gain = 2f32.powf(p.ev);
    if gain != 1.0 {
        for c in rgb.c.iter_mut() {
            c.par_iter_mut().for_each(|v| *v *= gain);
        }
    }
    let (sm, ss) = oklab_stats(rgb, |i| if alpha[i] > 0.5 { 1.0 } else { 0.0 });
    let k = p.harmonize;
    let dl = ((scene.0[0] - sm[0]) * 0.35 * k).clamp(-0.1, 0.1);
    let da = ((scene.0[1] - sm[1]) * 0.3 * k).clamp(-0.015, 0.015) + p.warmth * 0.004;
    let db = ((scene.0[2] - sm[2]) * 0.3 * k).clamp(-0.015, 0.015) + p.warmth * 0.02;
    let ratio = if ss > 1e-3 { (scene.1 / ss).clamp(0.75, 1.3).powf(0.4 * k) } else { 1.0 };
    let [r, g, b] = &mut rgb.c;
    r.par_iter_mut().zip(g.par_iter_mut()).zip(b.par_iter_mut()).for_each(|((r, g), b)| {
        let (l, a, bb) = linear_to_oklab(r.max(0.0), g.max(0.0), b.max(0.0));
        let l2 = ((l - sm[0]) * ratio + sm[0] + dl).max(0.0);
        let (nr, ng, nb) = oklab_to_linear(l2, a + da, bb + db);
        (*r, *g, *b) = (nr.max(0.0), ng.max(0.0), nb.max(0.0));
    });
    let mut parts = Vec::new();
    if dl.abs() > 0.02 || p.ev.abs() > 0.05 {
        parts.push(if dl + p.ev * 0.1 > 0.0 { "sáng hơn" } else { "tối hơn" });
    }
    if (da.abs() + db.abs()) > 0.006 {
        parts.push("ngả màu theo ánh sáng của cảnh");
    }
    if (ratio - 1.0).abs() > 0.04 {
        parts.push(if ratio > 1.0 { "tương phản hơn" } else { "dịu tương phản hơn" });
    }
    if parts.is_empty() {
        String::new()
    } else {
        format!("Chủ thể được chỉnh {} cho hợp cảnh. ", parts.join(", "))
    }
}

/// Place `cut` into `base`.
pub fn place(base: &Raster, cut: &Cutout, p: &Placement, seed: u32) -> Result<Placed> {
    let p = p.canonical();
    let (bw, bh) = (base.w as f32, base.h as f32);
    let th = ((p.height * bh).round() as usize).max(8);
    let tw = ((cut.w() as f32 * th as f32 / cut.h() as f32).round() as usize).max(1);
    if tw > base.w * 4 || th > base.h * 4 {
        return Err(Error::Invalid("chủ thể quá lớn so với ảnh".into()));
    }
    let mut note = String::new();

    // 1. Scale (linear light, premultiplied alpha), and mirror if asked.
    let scaled = planes_raster(cut.rgb.clone(), Some(cut.alpha.clone())).resized(tw, th)?;
    let (mut s, sa) = scaled.region(0, th);
    let mut a = sa.unwrap_or_else(|| vec![1.0; tw * th]);
    if p.flip {
        for c in s.c.iter_mut().chain(std::iter::once(&mut a)) {
            c.par_chunks_mut(tw).for_each(|row| row.reverse());
        }
    }
    let up = th as f32 / cut.h() as f32;
    if up > 1.25 {
        note.push_str(&format!(
            "Chủ thể được phóng to {up:.1} lần so với ảnh gốc của nó nên có thể mềm hơn xung quanh. "
        ));
    }

    // 2. Where it lands, and the work area (subject plus room for its shadow).
    let sx0 = (p.x * bw - tw as f32 / 2.0).round() as isize;
    let foot = (p.foot_y * bh).round() as isize;
    let sy0 = foot - th as isize;
    let clip = |v: isize, n: usize| v.clamp(0, n as isize) as usize;
    let subj = Rect {
        x0: clip(sx0, base.w),
        y0: clip(sy0, base.h),
        x1: clip(sx0 + tw as isize, base.w),
        y1: clip(foot, base.h),
    };
    if subj.is_empty() {
        return Err(Error::Invalid("vị trí đặt chủ thể nằm ngoài khung ảnh".into()));
    }
    let reach = (th as f32 * (0.25 + 0.75 * p.light_x.abs())) as isize;
    let work = Rect {
        x0: clip(sx0 - reach, base.w),
        y0: clip(sy0 - th as isize / 4, base.h),
        x1: clip(sx0 + tw as isize + reach, base.w),
        y1: clip(foot + (th as f32 * 0.06) as isize, base.h),
    };
    let (ww, wh) = (work.w(), work.h());
    let (mut b, _) = base.rect(work.x0, work.y0, work.x1, work.y1);
    // Subject coordinates of a work pixel, if it falls on the subject.
    let to_subject = |wx: usize, wy: usize| -> Option<usize> {
        let sx = (work.x0 + wx) as isize - sx0;
        let sy = (work.y0 + wy) as isize - sy0;
        (sx >= 0 && sy >= 0 && (sx as usize) < tw && (sy as usize) < th).then(|| sy as usize * tw + sx as usize)
    };

    // 3. Light, colour and contrast toward the scene around it.
    let scene = oklab_stats(&b, |_| 1.0);
    note.push_str(&harmonize(&mut s, &a, scene, &p));

    // 4. Same softness as the photo at that place.
    let bl = lightness(&b);
    let base_detail = detail(&bl, ww, wh, |_| true);
    let sl = lightness(&s);
    let interior = filters::gaussian(&a, tw, th, 2.0);
    let subj_detail = detail(&sl, tw, th, |i| interior[i] > 0.95);
    if base_detail > 0.0 && subj_detail > base_detail * 1.15 {
        let mut chosen = 0.0f32;
        for sigma in [0.4f32, 0.6, 0.8, 1.1, 1.5, 2.0, 2.8] {
            chosen = sigma;
            let blurred = filters::gaussian(&sl, tw, th, sigma);
            if detail(&blurred, tw, th, |i| interior[i] > 0.95) <= base_detail * 1.1 {
                break;
            }
        }
        soften(&mut s, &mut a, chosen);
    }

    // 5. Grain: add what the subject lacks compared with the photo.
    let sl = lightness(&s);
    let sigma_b = noise_floor(&bl, ww, wh);
    let sigma_s = noise_floor(&sl, tw, th);
    let grain = (sigma_b * sigma_b - sigma_s * sigma_s).max(0.0).sqrt().min(0.03);

    // 6. Shadows on the ground, unless the subject's base is outside the frame.
    if foot < base.h as isize - 2 {
        let mut cast = vec![0.0f32; ww * wh];
        let foot_w = foot - work.y0 as isize;
        let lean = -p.light_x * 0.9;
        for sy in 0..th {
            let hgt = (th - 1 - sy) as f32;
            for sx in 0..tw {
                let al = a[sy * tw + sx];
                if al < 0.4 {
                    continue;
                }
                let gx = (sx0 + sx as isize) as f32 + lean * hgt - work.x0 as f32;
                let gy = foot_w as f32 - 0.2 * hgt;
                if gx >= 0.0 && gy >= 0.0 && (gx as usize) < ww && (gy as usize) < wh {
                    let i = gy as usize * ww + gx as usize;
                    cast[i] = cast[i].max(al);
                }
            }
        }
        // Contact shadow: a dark, tight pool under each sole (the lowest solid pixel of each
        // column in the bottom eighth of the subject), plus a wide, faint ambient occlusion.
        let mut contact = vec![0.0f32; ww * wh];
        let low = th - (th / 8).max(1);
        let (above, below) = ((th as f32 * 0.012).max(1.0) as isize, (th as f32 * 0.008).max(1.0) as isize);
        for sx in 0..tw {
            let Some(sole) = (low..th).rev().find(|&sy| a[sy * tw + sx] > 0.5) else { continue };
            let x = sx0 + sx as isize - work.x0 as isize;
            if x < 0 || x as usize >= ww {
                continue;
            }
            let y_sole = sy0 + sole as isize - work.y0 as isize;
            for y in (y_sole - above)..=(y_sole + below) {
                if y >= 0 && (y as usize) < wh {
                    contact[y as usize * ww + x as usize] = 1.0;
                }
            }
        }
        let normalised = |v: Vec<f32>| {
            let m = v.iter().fold(0.0f32, |m, &x| m.max(x));
            if m > 1e-6 { v.into_iter().map(|x| x / m).collect() } else { v }
        };
        let tight = normalised(filters::gaussian(&contact, ww, wh, (th as f32 * 0.007).max(1.0)));
        let ambient = normalised(filters::gaussian(&contact, ww, wh, (th as f32 * 0.04).max(2.0)));
        let near = filters::gaussian(&cast, ww, wh, (th as f32 * 0.006).max(0.8));
        let far = filters::gaussian(&cast, ww, wh, (th as f32 * 0.03).max(1.5));
        let contact_k = 0.45 + 0.25 * p.shadow;
        for wy in 0..wh {
            let t = ((foot_w as f32 - wy as f32) / (0.2 * th as f32)).clamp(0.0, 1.0);
            for wx in 0..ww {
                let i = wy * ww + wx;
                let c = (near[i] * (1.0 - t) + far[i] * t) * (1.0 - 0.6 * t);
                let pool = (contact_k * tight[i]).max(0.22 * ambient[i]);
                let dark = 1.0 - (1.0 - p.shadow * 0.55 * c) * (1.0 - pool);
                let dark = dark.clamp(0.0, 0.85);
                if dark > 0.0 {
                    for ch in b.c.iter_mut() {
                        ch[i] *= 1.0 - dark;
                    }
                }
            }
        }
        if p.shadow > 0.05 {
            note.push_str("Đã thêm bóng đổ theo hướng sáng và bóng tiếp đất. ");
        } else {
            note.push_str("Đã thêm bóng tiếp đất. ");
        }
    }

    // 7. Light wrap: a little of the scene's light on the subject's edges.
    let wrap_sigma = (th as f32 * 0.02).max(1.0);
    let wrap: Vec<Vec<f32>> = b.c.iter().map(|c| filters::gaussian(c, ww, wh, wrap_sigma)).collect();
    let inner = filters::gaussian(&a, tw, th, (th as f32 * 0.01).max(1.0));
    let wrap_k = 0.18 * p.harmonize;

    // Ground texture in front of the feet: on grass, gravel or sand, the brighter strands of the
    // ground cover the lowest few percent of the subject. On a smooth floor there is no such
    // detail and nothing changes.
    let ground_hp = {
        let soft = filters::gaussian(&bl, ww, wh, (th as f32 * 0.004).max(1.2));
        bl.iter().zip(&soft).map(|(&l, &s)| smoothstep(0.004, 0.035, l - s)).collect::<Vec<f32>>()
    };
    let ground_band = (th as f32 * 0.03).max(2.0);
    let feet_visible = foot < base.h as isize - 2;

    // 8. Composite.
    let mut out = b.clone();
    for wy in 0..wh {
        for wx in 0..ww {
            let Some(si) = to_subject(wx, wy) else { continue };
            let i = wy * ww + wx;
            let mut al = a[si].clamp(0.0, 1.0);
            if feet_visible {
                let from_bottom = (th - 1 - si / tw) as f32;
                let t = (1.0 - from_bottom / ground_band).clamp(0.0, 1.0);
                al *= 1.0 - 0.8 * t * ground_hp[i];
            }
            if al <= 0.0 {
                continue;
            }
            let edge = (al * (1.0 - inner[si]) * 2.0).clamp(0.0, 1.0) * wrap_k;
            let (bx, by) = ((work.x0 + wx) as u32, (work.y0 + wy) as u32);
            let mut rgb = [s.c[0][si], s.c[1][si], s.c[2][si]];
            for (k, v) in rgb.iter_mut().enumerate() {
                *v += (wrap[k][i] - *v) * edge;
            }
            if grain > 0.0 {
                let (l, aa, bb) = linear_to_oklab(rgb[0].max(0.0), rgb[1].max(0.0), rgb[2].max(0.0));
                let (r, g, bl2) = oklab_to_linear((l + ops::grain_value(bx, by, seed) * grain).max(0.0), aa, bb);
                rgb = [r.max(0.0), g.max(0.0), bl2.max(0.0)];
            }
            for k in 0..3 {
                out.c[k][i] = b.c[k][i] * (1.0 - al) + rgb[k] * al;
            }
        }
    }
    Ok(Placed { raster: base.with_rect(work.x0, work.y0, &out, None, seed), rect: subj, note: note.trim().to_string() })
}

/// Linear planes of the whole raster (alpha dropped).
fn whole(r: &Raster) -> Planes {
    r.region(0, r.h).0
}

/// Put the subject of `base` (its matte `alpha`, full size) in front of `background`, which is
/// scaled to cover the frame. The subject's colour is drawn partly toward the new scene and the
/// new scene's light wraps its edges.
pub fn replace_background(
    base: &Raster,
    alpha: &Mask,
    background: &Raster,
    harmonize_k: f32,
    seed: u32,
) -> Result<Raster> {
    let (w, h) = (base.w, base.h);
    let alpha = alpha.resized(w, h);
    let s = (w as f32 / background.w as f32).max(h as f32 / background.h as f32);
    let (cw, ch) =
        (((background.w as f32 * s).ceil() as usize).max(w), ((background.h as f32 * s).ceil() as usize).max(h));
    let bg_full = background.resized(cw, ch)?;
    let (ox, oy) = ((cw - w) / 2, (ch - h) / 2);
    let (bg, _) = bg_full.rect(ox, oy, ox + w, oy + h);
    let mut fg = whole(base);
    let k = harmonize_k.clamp(0.0, 1.0);
    let p = Placement { harmonize: k, ..Placement::default() };
    let scene = oklab_stats(&bg, |_| 1.0);
    harmonize(&mut fg, &alpha.v, scene, &p);
    let long = w.max(h) as f32;
    let inner = filters::gaussian(&alpha.v, w, h, (long * 0.004).max(1.0));
    let wrap: Vec<Vec<f32>> = bg.c.iter().map(|c| filters::gaussian(c, w, h, (long * 0.01).max(1.0))).collect();
    let mut out = Planes::new(w, h, Space::LinearRgb);
    for (kc, o) in out.c.iter_mut().enumerate() {
        o.par_iter_mut().enumerate().for_each(|(i, v)| {
            let al = alpha.v[i].clamp(0.0, 1.0);
            let edge = (al * (1.0 - inner[i]) * 2.0).clamp(0.0, 1.0) * 0.2 * k;
            let f = fg.c[kc][i] + (wrap[kc][i] - fg.c[kc][i]) * edge;
            *v = bg.c[kc][i] * (1.0 - al) + f * al;
        });
    }
    Ok(base.with_rect(0, 0, &out, None, seed))
}

/// Blur what is behind the subject, as a wide-aperture lens would. `amount` 0–1 sets the blur
/// radius (up to about 2.5% of the long edge). Background colour is gathered only from
/// background pixels, so the subject does not leave a glow behind it.
pub fn blur_background(base: &Raster, alpha: &Mask, amount: f32, seed: u32) -> Result<Raster> {
    let (w, h) = (base.w, base.h);
    let alpha = alpha.resized(w, h);
    let amount = amount.clamp(0.0, 1.0);
    if amount <= 0.0 {
        return Ok(base.clone());
    }
    // Blur on a quarter-size copy (much faster; a strong blur loses nothing by it).
    let f = 4usize;
    let (sw, sh) = ((w / f).max(1), (h / f).max(1));
    let small = base.resized(sw, sh)?;
    let sa = alpha.resized(sw, sh);
    let (sp, _) = small.region(0, sh);
    let sigma = (sw.max(sh) as f32 * 0.025 * amount).max(0.5);
    let bgw: Vec<f32> = sa.v.iter().map(|&v| (1.0 - v).max(0.0)).collect();
    let den = filters::gaussian(&bgw, sw, sh, sigma);
    let mut blurred = Planes::new(sw, sh, Space::LinearRgb);
    for (o, c) in blurred.c.iter_mut().zip(&sp.c) {
        let pre: Vec<f32> = c.iter().zip(&bgw).map(|(&v, &k)| v * k).collect();
        let num = filters::gaussian(&pre, sw, sh, sigma);
        for i in 0..o.len() {
            o[i] = if den[i] > 1e-3 { num[i] / den[i] } else { c[i] };
        }
    }
    let up = planes_raster(blurred, None).resized(w, h)?;
    let (bp, _) = up.region(0, h);
    let orig = whole(base);
    let l = lightness(&orig);
    let sigma_n = noise_floor(&l, w, h);
    let mut out = Planes::new(w, h, Space::LinearRgb);
    for (kc, o) in out.c.iter_mut().enumerate() {
        o.par_iter_mut().enumerate().for_each(|(i, v)| {
            let al = alpha.v[i].clamp(0.0, 1.0);
            // Keep the photo's grain on the blurred background, as a real lens would.
            let nz = ops::grain_value((i % w) as u32, (i / w) as u32, seed.wrapping_add(kc as u32)) * sigma_n * 0.8;
            let bgv = (bp.c[kc][i] * (1.0 + nz)).max(0.0);
            *v = bgv * (1.0 - al) + orig.c[kc][i] * al;
        });
    }
    Ok(base.with_rect(0, 0, &out, None, seed))
}

/// The subject on a transparent background (edges freed of the old background colour).
pub fn transparent_background(base: &Raster, alpha: &Mask, seed: u32) -> Result<Raster> {
    let (w, h) = (base.w, base.h);
    let alpha = alpha.resized(w, h);
    let cut = Cutout::extract(base, Rect::full(w, h), &alpha)?;
    // `extract` trims to the subject; put it back on a full-size, fully transparent canvas.
    let tight = alpha.bbox(0.02).map(|r| r.grown(0.0, 2, w, h)).unwrap_or(Rect::full(w, h));
    let mut planes = whole(base);
    let mut a = vec![0.0f32; w * h];
    for y in 0..cut.h() {
        for x in 0..cut.w() {
            let (i, j) = ((tight.y0 + y) * w + tight.x0 + x, y * cut.w() + x);
            for k in 0..3 {
                planes.c[k][i] = cut.rgb.c[k][j];
            }
            a[i] = cut.alpha[j];
        }
    }
    Ok(base.with_rect(0, 0, &planes, Some(&a), seed))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::source::Pixels;

    fn raster(w: usize, h: usize, f: impl Fn(usize, usize) -> [u8; 3]) -> Raster {
        let data = (0..w * h).flat_map(|i| f(i % w, i / w)).collect();
        Raster { w, h, px: Pixels::U8 { data, ch: 3 } }
    }

    fn bytes(r: &Raster) -> &[u8] {
        match &r.px {
            Pixels::U8 { data, .. } => data,
            _ => &[],
        }
    }

    /// A red figure on a green screen, and its exact matte.
    fn figure() -> (Raster, Mask) {
        let (w, h) = (60usize, 120usize);
        let inside = |x: usize, y: usize| (15..45).contains(&x) && (10..115).contains(&y);
        let r = raster(w, h, |x, y| if inside(x, y) { [200, 40, 30] } else { [20, 220, 30] });
        let m = Mask::new(w, h, (0..w * h).map(|i| if inside(i % w, i / w) { 1.0 } else { 0.0 }).collect()).expect("m");
        (r, m)
    }

    #[test]
    fn extract_removes_the_old_background_from_soft_edges() {
        let (_, hard) = figure();
        let soft = hard.feathered(2.0);
        // A real soft edge: each pixel mixes red subject and green screen in linear light.
        let lin = |v: u8| crate::color::srgb_eotf(v as f32 / 255.0);
        let (fg, bg) = ([lin(200), lin(40), lin(30)], [lin(20), lin(220), lin(30)]);
        let data = soft
            .v
            .iter()
            .flat_map(|&a| {
                (0..3).map(move |k| (crate::color::encode_srgb(fg[k] * a + bg[k] * (1.0 - a)) * 255.0).round() as u8)
            })
            .collect();
        let src = Raster { w: soft.w, h: soft.h, px: Pixels::U8 { data, ch: 3 } };
        let cut = Cutout::extract(&src, Rect::full(src.w, src.h), &soft).expect("cut");
        // An edge pixel at about half coverage must not stay green-tinted.
        let (w, _) = (cut.w(), cut.h());
        let mut found = false;
        for (i, &al) in cut.alpha.iter().enumerate() {
            if (0.4..0.6).contains(&al) && (i / w) > 20 && (i / w) < 90 {
                let (r, g) = (cut.rgb.c[0][i], cut.rgb.c[1][i]);
                assert!(r > g, "edge pixel should look like the subject (red), r={r} g={g}");
                found = true;
            }
        }
        assert!(found, "test needs a half-covered pixel");
    }

    #[test]
    fn place_touches_only_the_subject_area() {
        let (src, m) = figure();
        let cut = Cutout::extract(&src, Rect::full(src.w, src.h), &m).expect("cut");
        let base = raster(400, 300, |x, y| [(80 + x % 50) as u8, (90 + y % 40) as u8, 120]);
        let p = Placement { x: 0.3, foot_y: 0.9, height: 0.5, shadow: 0.6, light_x: -0.5, ..Placement::default() };
        let placed = place(&base, &cut, &p, 3).expect("place");
        let (o, b) = (bytes(&placed.raster), bytes(&base));
        // Far corner: identical bytes.
        for (x, y) in [(390usize, 5usize), (395, 295), (350, 20)] {
            let i = (y * 400 + x) * 3;
            assert_eq!(&o[i..i + 3], &b[i..i + 3], "({x},{y}) must be untouched");
        }
        // Subject centre: red figure.
        let (cx, cy) = (120usize, 200usize);
        let i = (cy * 400 + cx) * 3;
        assert!(o[i] > o[i + 1] + 60, "subject should be red there: {:?}", &o[i..i + 3]);
        // Just right of the feet (light from the left): darker than before (shadow).
        let (sx, sy) = (placed.rect.x1 + 4, 268usize);
        let j = (sy * 400 + sx) * 3;
        let lum = |p: &[u8]| p[0] as u32 + p[1] as u32 + p[2] as u32;
        assert!(lum(&o[j..j + 3]) < lum(&b[j..j + 3]), "shadow expected right of the subject");
        assert!(placed.rect.y1 == 270 && placed.rect.h() == 150);
    }

    #[test]
    fn placement_outside_the_frame_is_an_error_and_values_are_clamped() {
        let (src, m) = figure();
        let cut = Cutout::extract(&src, Rect::full(src.w, src.h), &m).expect("cut");
        let base = raster(100, 100, |_, _| [100; 3]);
        let p = Placement { x: 1.5, foot_y: 0.5, height: 0.2, ..Placement::default() };
        assert!(place(&base, &cut, &p, 1).is_err());
        let c = Placement { x: f32::NAN, shadow: 7.0, ..Placement::default() }.canonical();
        assert_eq!((c.x, c.shadow), (0.5, 1.0));
    }

    #[test]
    fn background_edits_keep_the_subject() {
        let (src, m) = figure();
        let sky = raster(90, 60, |_, y| [60, 110, (200 - y) as u8]);
        let swapped = replace_background(&src, &m, &sky, 0.5, 1).expect("replace");
        let o = bytes(&swapped);
        let at = |x: usize, y: usize| &o[(y * 60 + x) * 3..(y * 60 + x) * 3 + 3];
        assert!(at(2, 60)[2] > 120 && at(2, 60)[1] < 150, "background is now the sky: {:?}", at(2, 60));
        assert!(at(30, 60)[0] > 150, "subject stays red: {:?}", at(30, 60));

        let blurred = blur_background(&src, &m, 1.0, 1).expect("blur");
        assert_eq!((blurred.w, blurred.h), (60, 120));

        let cut = transparent_background(&src, &m, 1).expect("cutout");
        let Pixels::U8 { data, ch: 4 } = &cut.px else { panic!("expected RGBA") };
        assert_eq!(data[(60 * 60 + 2) * 4 + 3], 0, "background transparent");
        assert_eq!(data[(60 * 60 + 30) * 4 + 3], 255, "subject opaque");
    }

    #[test]
    fn the_blur_amount_can_be_changed_from_the_same_matte() {
        // A striped background, so the amount of blur shows as how much the stripes fade.
        let (w, h) = (160usize, 120usize);
        let inside = |x: usize, y: usize| (60..100).contains(&x) && (20..110).contains(&y);
        let src = raster(w, h, |x, y| {
            if inside(x, y) {
                [200, 40, 30]
            } else if (x / 4) % 2 == 0 {
                [230, 230, 230]
            } else {
                [30, 30, 30]
            }
        });
        let m = Mask::new(w, h, (0..w * h).map(|i| if inside(i % w, i / w) { 1.0 } else { 0.0 }).collect()).expect("m");
        let spread = |r: &Raster| {
            let o = bytes(r);
            let row: Vec<f32> = (0..40).map(|x| o[(60 * w + x) * 3] as f32).collect();
            let mean = row.iter().sum::<f32>() / row.len() as f32;
            (row.iter().map(|v| (v - mean).powi(2)).sum::<f32>() / row.len() as f32).sqrt()
        };
        let none = blur_background(&src, &m, 0.0, 3).expect("0");
        assert_eq!(bytes(&none), bytes(&src), "amount 0 is the photo unchanged");
        let (weak, strong) =
            (blur_background(&src, &m, 0.3, 3).expect("0.3"), blur_background(&src, &m, 0.9, 3).expect("0.9"));
        assert!(spread(&strong) < spread(&weak) && spread(&weak) < spread(&src), "more amount, more blur");
        assert_eq!(bytes(&weak), bytes(&blur_background(&src, &m, 0.3, 3).expect("again")), "same input, same pixels");
        let o = bytes(&strong);
        assert_eq!(&o[(60 * w + 80) * 3..(60 * w + 80) * 3 + 3], &[200, 40, 30], "subject stays sharp");
    }

    #[test]
    fn transparent_background_frees_the_subject() {
        let (src, m) = figure();
        let cut = transparent_background(&src, &m, 1).expect("cutout");
        let Pixels::U8 { data, ch: 4 } = &cut.px else { panic!("expected RGBA") };
        assert_eq!(data[(60 * 60 + 2) * 4 + 3], 0, "background transparent");
        assert_eq!(data[(60 * 60 + 30) * 4 + 3], 255, "subject opaque");
    }
}
