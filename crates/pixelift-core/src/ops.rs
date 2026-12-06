//! Edit operations.
//!
//! Every operation is a pure function of (pixels, parameters, position, seed). Radii are
//! fractions of the image's long edge, so the low-resolution preview and the full-resolution
//! export show the same picture. The declaration in [`schema`] is the single source for the
//! UI's sliders, for what Claude is allowed to plan, and for validation.

use rayon::prelude::*;
use serde::Serialize;

use crate::color::{Planes, Space, luminance, smoothstep};
use crate::filters;
use crate::recipe::Step;

#[derive(Clone, Debug, Serialize)]
pub struct ParamSpec {
    pub name: &'static str,
    pub label: &'static str,
    pub min: f32,
    pub max: f32,
    pub default: f32,
    pub step: f32,
}

#[derive(Clone, Debug, Serialize)]
pub struct OpSpec {
    pub op: &'static str,
    pub label: &'static str,
    /// UI group: light, color, detail, effects.
    pub group: &'static str,
    pub description: &'static str,
    pub params: Vec<ParamSpec>,
    /// Position in the processing order (lower runs first). Independent of UI order.
    #[serde(skip)]
    pub stage: u8,
    /// Guidance for the planner: where natural results usually live.
    pub typical: &'static str,
}

const fn p(name: &'static str, label: &'static str, min: f32, max: f32, default: f32, step: f32) -> ParamSpec {
    ParamSpec { name, label, min, max, default, step }
}

/// All operations, in the order the UI shows them.
pub fn schema() -> Vec<OpSpec> {
    vec![
        OpSpec {
            op: "exposure",
            label: "Phơi sáng",
            group: "light",
            description: "Làm sáng hoặc tối toàn ảnh theo số stop, giữ vùng trắng không bị cháy thêm.",
            params: vec![p("ev", "Độ sáng (EV)", -3.0, 3.0, 0.0, 0.01)],
            stage: 30,
            typical: "±0.7 EV; trên +1.5 EV lộ nhiễu và sọc màu ở ảnh 8-bit",
        },
        OpSpec {
            op: "contrast",
            label: "Tương phản",
            group: "light",
            description: "Đường cong chữ S quanh vùng trung tính, giữ điểm đen và điểm trắng.",
            params: vec![p("amount", "Mức độ", -1.0, 1.0, 0.0, 0.01)],
            stage: 50,
            typical: "±0.25; cao hơn làm ảnh gắt, mất chuyển sắc vùng trung tính",
        },
        OpSpec {
            op: "highlights",
            label: "Vùng sáng",
            group: "light",
            description: "Kéo lại chi tiết vùng sáng (âm) hoặc làm sáng thêm (dương), không tạo viền.",
            params: vec![p("amount", "Mức độ", -1.0, 1.0, 0.0, 0.01)],
            stage: 40,
            typical: "−0.2…−0.5; dưới −0.7 làm vùng cháy thành xám và bệt da",
        },
        OpSpec {
            op: "shadows",
            label: "Vùng tối",
            group: "light",
            description: "Mở vùng tối (dương) hoặc làm sâu thêm (âm), giữ điểm đen.",
            params: vec![p("amount", "Mức độ", -1.0, 1.0, 0.0, 0.01)],
            stage: 41,
            typical: "0.15…0.4; trên 0.6 làm vùng tối đục, nhiễu, giả HDR",
        },
        OpSpec {
            op: "levels",
            label: "Điểm đen / trắng",
            group: "light",
            description: "Đặt lại điểm đen và điểm trắng để ảnh dùng hết dải tông.",
            params: vec![p("black", "Điểm đen", 0.0, 0.25, 0.0, 0.002), p("white", "Điểm trắng", 0.0, 0.3, 0.0, 0.002)],
            stage: 20,
            typical: "theo phần trăm vị của ảnh; quá tay làm bệt vùng tối hoặc cháy vùng sáng",
        },
        OpSpec {
            op: "white_balance",
            label: "Cân bằng trắng",
            group: "color",
            description: "Nhiệt độ màu (xanh ↔ vàng) và sắc thái (lục ↔ hồng).",
            params: vec![p("temp", "Nhiệt độ", -1.0, 1.0, 0.0, 0.005), p("tint", "Sắc thái", -1.0, 1.0, 0.0, 0.005)],
            stage: 25,
            typical: "±0.15; không trung hoà ánh sáng có chủ ý (hoàng hôn, nến)",
        },
        OpSpec {
            op: "vibrance",
            label: "Độ rực (vibrance)",
            group: "color",
            description: "Tăng màu ở vùng còn nhạt, giữ nguyên vùng đã đậm và bảo vệ màu da.",
            params: vec![p("amount", "Mức độ", -1.0, 1.0, 0.0, 0.01)],
            stage: 60,
            typical: "0.1…0.3; ưu tiên dùng thay cho độ bão hoà",
        },
        OpSpec {
            op: "saturation",
            label: "Độ bão hoà",
            group: "color",
            description: "Tăng hoặc giảm đều mọi màu.",
            params: vec![p("amount", "Mức độ", -1.0, 1.0, 0.0, 0.01)],
            stage: 61,
            typical: "±0.1; trên 0.2 làm cây cỏ chói, da cam, cháy kênh màu",
        },
        OpSpec {
            op: "denoise",
            label: "Khử nhiễu",
            group: "detail",
            description: "Khử nhiễu màu và nhiễu sáng, giữ cạnh. Chạy trước mọi bước khác.",
            params: vec![p("luma", "Nhiễu sáng", 0.0, 1.0, 0.0, 0.01), p("chroma", "Nhiễu màu", 0.0, 1.0, 0.0, 0.01)],
            stage: 10,
            typical: "luma 0.2…0.5, chroma 0.5…0.8; luma trên 0.6 làm bề mặt như sáp",
        },
        OpSpec {
            op: "sharpen",
            label: "Làm nét",
            group: "detail",
            description: "Làm nét kênh sáng, giới hạn vượt ngưỡng để không tạo viền sáng.",
            params: vec![p("amount", "Mức độ", 0.0, 1.0, 0.0, 0.01), p("radius", "Bán kính", 0.5, 3.0, 1.0, 0.05)],
            stage: 80,
            typical: "0.2…0.5 với bán kính nhỏ; cao hơn làm sạn da và nét giả",
        },
        OpSpec {
            op: "clarity",
            label: "Độ trong (clarity)",
            group: "detail",
            description: "Tương phản cục bộ ở vùng trung tính, dùng bộ lọc giữ cạnh để tránh viền.",
            params: vec![p("amount", "Mức độ", -1.0, 1.0, 0.0, 0.01)],
            stage: 70,
            typical: "0.05…0.2; trên 0.35 tạo viền ở đường chân trời, sạn da. Tránh dùng trên mặt người",
        },
        OpSpec {
            op: "grain",
            label: "Hạt (grain)",
            group: "effects",
            description: "Thêm hạt mịn theo độ sáng để bề mặt không bị trơn sau khi khử nhiễu.",
            params: vec![p("amount", "Mức độ", 0.0, 1.0, 0.0, 0.01), p("size", "Cỡ hạt", 0.5, 3.0, 1.0, 0.05)],
            stage: 90,
            typical: "0.1…0.3, khớp với nhiễu gốc của ảnh",
        },
    ]
}

pub fn spec(op: &str) -> Option<OpSpec> {
    schema().into_iter().find(|s| s.op == op)
}

/// Position-dependent context for one render.
#[derive(Clone, Copy, Debug)]
pub struct Ctx {
    /// Long edge of the complete image being rendered, in pixels. Radii scale with it.
    pub long_edge: f32,
    /// Offset of this region inside the complete image, so position-seeded effects (grain)
    /// are identical whether the image is rendered whole or in strips.
    pub x0: usize,
    pub y0: usize,
    pub seed: u32,
}

/// Whether a step changes anything. Decided from its primary parameters.
pub fn is_active(step: &Step) -> bool {
    if !step.enabled || !(step.strength > 0.0) {
        return false;
    }
    let Some(spec) = spec(&step.op) else { return false };
    let g = |n: &str| step.get(&spec, n);
    match step.op.as_str() {
        "levels" => g("black") > 0.0 || g("white") > 0.0,
        "white_balance" => g("temp") != 0.0 || g("tint") != 0.0,
        "exposure" => g("ev") != 0.0,
        "denoise" => g("luma") > 0.0 || g("chroma") > 0.0,
        "highlights" | "shadows" | "contrast" | "vibrance" | "saturation" | "clarity" | "sharpen" | "grain" => {
            g("amount") != 0.0
        }
        _ => false,
    }
}

fn px(fraction: f32, long_edge: f32, min: usize) -> usize {
    ((fraction * long_edge).round() as usize).max(min)
}

const TONE_RADIUS: f32 = 0.02;
const CLARITY_RADIUS: f32 = 0.025;
const DENOISE_RADIUS: f32 = 0.0035;

fn sharpen_sigma(radius: f32, long_edge: f32) -> f32 {
    (radius * long_edge / 3000.0).max(0.5)
}

/// Rows of real context a step needs above and below a region for an exact result.
pub fn pad(step: &Step, long_edge: f32) -> usize {
    if !is_active(step) {
        return 0;
    }
    let Some(spec) = spec(&step.op) else { return 0 };
    match step.op.as_str() {
        "highlights" | "shadows" => filters::guided_pad(px(TONE_RADIUS, long_edge, 2)),
        "clarity" => filters::guided_pad(px(CLARITY_RADIUS, long_edge, 2)),
        "denoise" => {
            filters::guided_pad(px(DENOISE_RADIUS, long_edge, 2))
                + filters::guided_pad(2 * px(DENOISE_RADIUS, long_edge, 2))
        }
        "sharpen" => filters::gaussian_pad(sharpen_sigma(step.get(&spec, "radius"), long_edge)) + 1,
        _ => 0,
    }
}

/// Apply one step in place. The planes are converted to the space the operation needs.
pub fn apply(img: &mut Planes, step: &Step, ctx: Ctx) {
    if !is_active(step) {
        return;
    }
    let Some(spec) = spec(&step.op) else { return };
    let g = |n: &str| step.get(&spec, n);
    let strength = step.strength.clamp(0.0, 1.0);
    let needs = match step.op.as_str() {
        "levels" | "white_balance" | "exposure" => Space::LinearRgb,
        _ => Space::Oklab,
    };
    img.to_space(needs);
    // Partial strength blends the result with the input in the space the operation worked in.
    let before = (strength < 1.0).then(|| img.c.clone());

    match step.op.as_str() {
        "levels" => levels(img, g("black"), g("white")),
        "white_balance" => white_balance(img, g("temp"), g("tint")),
        "exposure" => exposure(img, g("ev")),
        "highlights" => tone_region(img, 0.0, g("amount"), ctx),
        "shadows" => tone_region(img, g("amount"), 0.0, ctx),
        "contrast" => contrast(img, g("amount")),
        "vibrance" => vibrance(img, g("amount")),
        "saturation" => saturation(img, g("amount")),
        "denoise" => denoise(img, g("luma"), g("chroma"), ctx),
        "clarity" => clarity(img, g("amount"), ctx),
        "sharpen" => sharpen(img, g("amount"), g("radius"), ctx),
        "grain" => grain(img, g("amount"), g("size"), ctx),
        _ => {}
    }

    if let Some(before) = before {
        for (plane, old) in img.c.iter_mut().zip(&before) {
            plane.par_iter_mut().zip(old.par_iter()).for_each(|(v, &o)| *v = o + (*v - o) * strength);
        }
    }
}

fn for_each_pixel(img: &mut Planes, f: impl Fn(&mut f32, &mut f32, &mut f32) + Sync) {
    let [a, b, c] = &mut img.c;
    let chunk = 16 * 1024;
    a.par_chunks_mut(chunk).zip(b.par_chunks_mut(chunk)).zip(c.par_chunks_mut(chunk)).for_each(|((a, b), c)| {
        for i in 0..a.len() {
            f(&mut a[i], &mut b[i], &mut c[i]);
        }
    });
}

/// Gain with a shoulder: behaves like `gain * m` in the shadows and midtones and approaches 1
/// as `m` approaches 1, so brightening never pushes existing detail into clipping.
#[inline]
fn shoulder_gain(m: f32, gain: f32) -> f32 {
    if gain <= 1.0 || m <= 0.0 {
        return gain * m.max(0.0);
    }
    // The exponent is limited so the curve stays monotonic for any gain.
    let k = (1.0 + 0.9 / (gain - 1.0)).min(2.5);
    let mm = m.min(1.0);
    let out = gain * mm / (1.0 + (gain - 1.0) * mm.powf(k));
    // Scene values above 1 keep their relative order.
    if m > 1.0 { out * m } else { out }
}

/// Scale a pixel so its brightest channel follows the shouldered gain, keeping hue.
#[inline]
fn apply_gain(r: &mut f32, g: &mut f32, b: &mut f32, gain: f32) {
    let m = r.max(*g).max(*b);
    if m <= 0.0 {
        return;
    }
    let k = shoulder_gain(m, gain) / m;
    *r *= k;
    *g *= k;
    *b *= k;
}

fn exposure(img: &mut Planes, ev: f32) {
    let gain = 2f32.powf(ev);
    for_each_pixel(img, |r, g, b| apply_gain(r, g, b, gain));
}

fn levels(img: &mut Planes, black: f32, white: f32) {
    // The sliders are in display terms; convert to linear light.
    let b_lin = black.max(0.0).powf(2.2);
    let w_lin = (1.0 - white).clamp(0.05, 1.0).powf(2.2);
    let inv = 1.0 / (1.0 - b_lin);
    let gain = (1.0 - b_lin) / (w_lin - b_lin).max(1e-3);
    for_each_pixel(img, |r, g, b| {
        *r = ((*r - b_lin) * inv).max(0.0);
        *g = ((*g - b_lin) * inv).max(0.0);
        *b = ((*b - b_lin) * inv).max(0.0);
        apply_gain(r, g, b, gain);
    });
}

/// Channel gains for a white-balance setting, normalised so a neutral grey keeps its luminance.
pub fn white_balance_gains(temp: f32, tint: f32) -> (f32, f32, f32) {
    let (r, g, b) = ((0.45 * temp).exp(), (-0.30 * tint).exp(), (-0.45 * temp).exp());
    let y = luminance(r, g, b);
    (r / y, g / y, b / y)
}

fn white_balance(img: &mut Planes, temp: f32, tint: f32) {
    let (gr, gg, gb) = white_balance_gains(temp, tint);
    for_each_pixel(img, |r, g, b| {
        *r *= gr;
        *g *= gg;
        *b *= gb;
        // A channel pushed past white would clip and shift hue: scale the pixel back instead.
        let m = r.max(*g).max(*b);
        if m > 1.0 {
            let before = m / gr.max(gg).max(gb);
            if before <= 1.0 {
                *r /= m;
                *g /= m;
                *b /= m;
            }
        }
    });
}

/// Shadows and highlights. A guided-filter base decides which region a pixel belongs to, so
/// the adjustment follows large shapes and local contrast survives without halos.
fn tone_region(img: &mut Planes, shadows: f32, highlights: f32, ctx: Ctx) {
    let r = px(TONE_RADIUS, ctx.long_edge, 2);
    let base = filters::guided(&img.c[0], &img.c[0], img.w, img.h, r, 0.01);
    let [l, a, b] = &mut img.c;
    l.par_iter_mut().zip(a.par_iter_mut()).zip(b.par_iter_mut()).zip(base.par_iter()).for_each(|(((l, a), b), &lb)| {
        let l0 = *l;
        if l0 <= 1e-4 {
            return;
        }
        let mut delta = 0.0;
        if shadows != 0.0 {
            // Strongest in deep shadow, gone by the midtones; pure black stays black.
            let w = (1.0 - smoothstep(0.05, 0.6, lb)).powf(1.3) * smoothstep(0.0, 0.08, l0);
            delta += shadows * 0.32 * w;
        }
        if highlights != 0.0 {
            // Strongest in bright areas; clipped white stays white.
            let w = smoothstep(0.5, 0.95, lb) * (1.0 - smoothstep(0.94, 1.0, l0));
            delta += highlights * 0.30 * w;
        }
        let l1 = (l0 + delta).max(0.0);
        // Scaling a and b with L is what a real change of light does (see module docs).
        let k = (l1 / l0).clamp(0.4, 2.5);
        *l = l1;
        *a *= k;
        *b *= k;
    });
}

fn contrast(img: &mut Planes, amount: f32) {
    const PIVOT: f32 = 0.58; // Oklab lightness of an 18% grey
    let gamma = 2f32.powf(amount);
    let [l, a, b] = &mut img.c;
    l.par_iter_mut().zip(a.par_iter_mut()).zip(b.par_iter_mut()).for_each(|((l, a), b)| {
        let l0 = *l;
        if l0 <= 1e-4 || l0 >= 1.0 {
            return;
        }
        let l1 = if l0 < PIVOT {
            PIVOT * (l0 / PIVOT).powf(gamma)
        } else {
            1.0 - (1.0 - PIVOT) * ((1.0 - l0) / (1.0 - PIVOT)).powf(gamma)
        };
        let k = (l1 / l0).powf(0.8).clamp(0.4, 2.5);
        *l = l1;
        *a *= k;
        *b *= k;
    });
}

fn saturation(img: &mut Planes, amount: f32) {
    let k = (1.0 + amount).max(0.0);
    let [_, a, b] = &mut img.c;
    a.par_iter_mut().zip(b.par_iter_mut()).for_each(|(a, b)| {
        *a *= k;
        *b *= k;
    });
}

fn vibrance(img: &mut Planes, amount: f32) {
    let [_, a, b] = &mut img.c;
    a.par_iter_mut().zip(b.par_iter_mut()).for_each(|(a, b)| {
        let c = a.hypot(*b);
        if c < 1e-5 {
            return;
        }
        let k = if amount >= 0.0 {
            // Muted colours get the most; colours that are already strong get almost none.
            let room = 1.0 - smoothstep(0.05, 0.24, c);
            // Skin sits around 35..75 degrees of Oklab hue at moderate chroma: go easy there.
            let hue = b.atan2(*a).to_degrees();
            let skin = (1.0 - ((hue - 55.0).abs() / 24.0).min(1.0))
                * smoothstep(0.02, 0.05, c)
                * (1.0 - smoothstep(0.14, 0.2, c));
            1.0 + amount * 0.9 * room * (1.0 - 0.65 * skin)
        } else {
            1.0 + amount * 0.8
        };
        *a *= k;
        *b *= k;
    });
}

fn denoise(img: &mut Planes, luma: f32, chroma: f32, ctx: Ctx) {
    let r = px(DENOISE_RADIUS, ctx.long_edge, 2);
    let (w, h) = (img.w, img.h);
    if chroma > 0.0 {
        // Colour noise is low-frequency and ugly: smooth a and b over a wider window, with L
        // as the guide so colour does not bleed across luminance edges.
        let eps = (0.012 + 0.07 * chroma).powi(2);
        let mix = (chroma * 1.25).min(1.0);
        for i in 1..3 {
            let f = filters::guided(&img.c[0], &img.c[i], w, h, 2 * r, eps);
            img.c[i].par_iter_mut().zip(f.par_iter()).for_each(|(v, &f)| *v += (f - *v) * mix);
        }
    }
    if luma > 0.0 {
        // Luminance noise carries the texture: only flatten what is well below edge contrast.
        let eps = (0.004 + 0.03 * luma).powi(2);
        let f = filters::guided(&img.c[0], &img.c[0], w, h, r, eps);
        let mix = luma.min(1.0);
        img.c[0].par_iter_mut().zip(f.par_iter()).for_each(|(v, &f)| *v += (f - *v) * mix);
    }
}

fn clarity(img: &mut Planes, amount: f32, ctx: Ctx) {
    let r = px(CLARITY_RADIUS, ctx.long_edge, 2);
    let base = filters::guided(&img.c[0], &img.c[0], img.w, img.h, r, 0.04 * 0.04);
    img.c[0].par_iter_mut().zip(base.par_iter()).for_each(|(l, &base)| {
        let l0 = *l;
        // Midtones only: leave deep shadows and bright highlights alone.
        let mid = (1.0 - (2.0 * l0 - 1.0).powi(2)).clamp(0.0, 1.0);
        *l = (l0 + amount * 0.9 * (l0 - base) * mid).max(0.0);
    });
}

fn sharpen(img: &mut Planes, amount: f32, radius: f32, ctx: Ctx) {
    let sigma = sharpen_sigma(radius, ctx.long_edge);
    let (w, h) = (img.w, img.h);
    let blur = filters::gaussian(&img.c[0], w, h, sigma);
    let (lo, hi) = filters::local_min_max(&img.c[0], w, h);
    img.c[0].par_iter_mut().enumerate().for_each(|(i, l)| {
        let l0 = *l;
        let d = l0 - blur[i];
        // Coring: differences at noise level are not sharpened.
        let d = d * smoothstep(0.0015, 0.006, d.abs());
        // Overshoot limit: stay close to what the neighbourhood already contains (no halos).
        let span = (hi[i] - lo[i]).max(0.0);
        *l = (l0 + amount * 1.6 * d).clamp(lo[i] - 0.06 * span, hi[i] + 0.06 * span).max(0.0);
    });
}

#[inline]
fn hash(mut x: u32) -> u32 {
    x ^= x >> 16;
    x = x.wrapping_mul(0x7feb_352d);
    x ^= x >> 15;
    x = x.wrapping_mul(0x846c_a68b);
    x ^ (x >> 16)
}

/// Roughly Gaussian value in about -2..2 for a lattice point, from four hashed uniforms.
#[inline]
fn lattice_noise(x: u32, y: u32, seed: u32) -> f32 {
    let h = hash(x.wrapping_mul(0x9e37_79b1) ^ hash(y.wrapping_add(seed.wrapping_mul(0x85eb_ca6b))));
    let h2 = hash(h ^ 0x68bc_21eb);
    let u = |v: u32| (v & 0xffff) as f32 / 65535.0;
    (u(h) + u(h >> 16) + u(h2) + u(h2 >> 16) - 2.0) * 1.732
}

/// Seeded, roughly Gaussian grain value for a pixel position (about -2..2).
#[inline]
pub fn grain_value(x: u32, y: u32, seed: u32) -> f32 {
    lattice_noise(x, y, seed)
}

/// Seeded value in -0.5..0.5 for a pixel position: used for export dither.
#[inline]
pub fn dither_noise(x: u32, y: u32, seed: u32) -> f32 {
    let h = hash(x.wrapping_mul(0x9e37_79b1) ^ hash(y ^ seed.wrapping_mul(0xc2b2_ae35)));
    // Triangular distribution: difference of two uniforms, scaled to +-0.5.
    ((h & 0xffff) as f32 - (h >> 16) as f32) / 65535.0 * 0.5
}

fn grain(img: &mut Planes, amount: f32, size: f32, ctx: Ctx) {
    let cell = (size * ctx.long_edge / 2500.0).max(1.0);
    let (w, x0, y0, seed) = (img.w, ctx.x0, ctx.y0, ctx.seed);
    img.c[0].par_chunks_mut(w).enumerate().for_each(|(y, row)| {
        let gy = (y + y0) as f32 / cell;
        let (iy, fy) = (gy.floor() as u32, gy.fract());
        for (x, l) in row.iter_mut().enumerate() {
            let gx = (x + x0) as f32 / cell;
            let (ix, fx) = (gx.floor() as u32, gx.fract());
            let n = if cell <= 1.0 {
                lattice_noise(ix, iy, seed)
            } else {
                // Bilinear blend of lattice values gives grain a size without visible cells.
                let top = lattice_noise(ix, iy, seed) * (1.0 - fx) + lattice_noise(ix + 1, iy, seed) * fx;
                let bot = lattice_noise(ix, iy + 1, seed) * (1.0 - fx) + lattice_noise(ix + 1, iy + 1, seed) * fx;
                (top * (1.0 - fy) + bot * fy) * 1.5
            };
            let l0 = *l;
            // Film-like: most visible in the midtones, fading in deep shadow and near white.
            let w = (4.0 * l0 * (1.0 - l0)).clamp(0.0, 1.0).sqrt();
            *l = (l0 + amount * 0.035 * n * w).max(0.0);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::recipe::Recipe;

    fn test_image(w: usize, h: usize) -> Planes {
        let mut img = Planes::new(w, h, Space::LinearRgb);
        for y in 0..h {
            for x in 0..w {
                let i = y * w + x;
                let t = x as f32 / w as f32;
                let n = (lattice_noise(x as u32, y as u32, 3) * 0.01).abs();
                img.c[0][i] = (0.05 + 0.8 * t + n).min(1.0);
                img.c[1][i] = (0.10 + 0.5 * (y as f32 / h as f32) + n).min(1.0);
                img.c[2][i] = (0.60 - 0.5 * t + n).clamp(0.0, 1.0);
            }
        }
        img
    }

    fn ctx(img: &Planes) -> Ctx {
        Ctx { long_edge: img.w.max(img.h) as f32, x0: 0, y0: 0, seed: 11 }
    }

    fn step(op: &str, params: &[(&str, f32)]) -> Step {
        let spec = spec(op).expect("known op");
        let mut s = Step::neutral(&spec);
        for (k, v) in params {
            s.params.insert((*k).to_string(), *v);
        }
        s
    }

    #[test]
    fn every_op_is_inactive_at_neutral_and_finite_at_extremes() {
        for spec in schema() {
            let neutral = Step::neutral(&spec);
            assert!(!is_active(&neutral), "{} should be neutral by default", spec.op);
            for extreme in [0usize, 1] {
                let mut s = Step::neutral(&spec);
                for p in &spec.params {
                    s.params.insert(p.name.to_string(), if extreme == 0 { p.min } else { p.max });
                }
                for (w, h) in [(1usize, 1usize), (7, 5), (64, 48)] {
                    let mut img = test_image(w, h);
                    let c = ctx(&img);
                    apply(&mut img, &s, c);
                    img.to_space(Space::LinearRgb);
                    assert!(img.c.iter().all(|p| p.iter().all(|v| v.is_finite())), "{} non-finite at {w}x{h}", spec.op);
                }
            }
        }
    }

    #[test]
    fn strength_zero_and_disabled_do_nothing() {
        let img0 = test_image(32, 24);
        for mut s in [step("exposure", &[("ev", 1.0)]), step("clarity", &[("amount", 0.5)])] {
            s.strength = 0.0;
            let mut img = img0.clone();
            apply(&mut img, &s, ctx(&img0));
            assert_eq!(img.c, img0.c);
            s.strength = 1.0;
            s.enabled = false;
            apply(&mut img, &s, ctx(&img0));
            assert_eq!(img.c, img0.c);
        }
    }

    #[test]
    fn exposure_is_monotonic_and_never_exceeds_white() {
        let mut prev = 0.0;
        for i in 0..=100 {
            let m = i as f32 / 100.0;
            let v = shoulder_gain(m, 4.0);
            assert!(v >= prev - 1e-6 && v <= 1.0 + 1e-6, "m={m} v={v}");
            prev = v;
        }
        // More exposure is never darker.
        let base = test_image(16, 16);
        let mut a = base.clone();
        let mut b = base.clone();
        apply(&mut a, &step("exposure", &[("ev", 0.5)]), ctx(&base));
        apply(&mut b, &step("exposure", &[("ev", 1.0)]), ctx(&base));
        assert!(a.c[1].iter().zip(&b.c[1]).all(|(x, y)| y >= x));
    }

    #[test]
    fn white_balance_keeps_grey_luminance() {
        for (t, n) in [(0.3, 0.0), (-0.5, 0.2), (1.0, -1.0)] {
            let (r, g, b) = white_balance_gains(t, n);
            assert!((luminance(r, g, b) - 1.0).abs() < 1e-5);
        }
    }

    #[test]
    fn grain_is_deterministic_and_position_based() {
        let base = test_image(40, 30);
        let s = step("grain", &[("amount", 0.5)]);
        let mut a = base.clone();
        let mut b = base.clone();
        apply(&mut a, &s, ctx(&base));
        apply(&mut b, &s, ctx(&base));
        assert_eq!(a.c, b.c);
        let mut c = base.clone();
        apply(&mut c, &s, Ctx { seed: 12, ..ctx(&base) });
        assert_ne!(a.c[0], c.c[0]);
    }

    #[test]
    fn neutral_recipe_has_no_padding() {
        let r = Recipe::neutral(1);
        assert_eq!(r.steps.iter().map(|s| pad(s, 4000.0)).sum::<usize>(), 0);
    }
}
