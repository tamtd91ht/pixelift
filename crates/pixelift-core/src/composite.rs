//! Putting a generative model's output back into the photograph.
//!
//! A hosted editing model returns a whole new frame, usually at about one or two megapixels,
//! with small colour drift everywhere and softened detail. Pixelift never ships that frame.
//! It finds where the model actually changed content, and blends only that region over the
//! original full-resolution pixels, matched in colour and grain. Everything else stays the
//! photograph the user opened.

use rayon::prelude::*;

use crate::analyze::noise_floor;
use crate::color::{Planes, Space, encode_srgb, linear_to_oklab, oklab_to_linear, smoothstep};
use crate::error::{Error, Result};
use crate::filters;
use crate::ops;
use crate::source::{Pixels, Raster};

pub struct Composite {
    pub raster: Raster,
    /// Share of the frame taken from the model, in percent.
    pub changed_area_pct: f32,
    /// What happened, for the user.
    pub note: String,
}

/// Long edge of the analysis copy used to find the changed region.
const WORK_LONG_EDGE: usize = 1024;
/// Oklab distance below which a difference is treated as codec drift, and above which it is content.
const DIFF_LOW: f32 = 0.035;
const DIFF_HIGH: f32 = 0.09;

fn oklab_planes(r: &Raster) -> Planes {
    let (mut p, _) = r.region(0, r.h);
    p.to_space(Space::Oklab);
    p
}

fn sample_bilinear(mask: &[f32], mw: usize, mh: usize, u: f32, v: f32) -> f32 {
    let x = (u * mw as f32 - 0.5).clamp(0.0, (mw - 1) as f32);
    let y = (v * mh as f32 - 0.5).clamp(0.0, (mh - 1) as f32);
    let (x0, y0) = (x as usize, y as usize);
    let (x1, y1) = ((x0 + 1).min(mw - 1), (y0 + 1).min(mh - 1));
    let (fx, fy) = (x - x0 as f32, y - y0 as f32);
    let top = mask[y0 * mw + x0] * (1.0 - fx) + mask[y0 * mw + x1] * fx;
    let bot = mask[y1 * mw + x0] * (1.0 - fx) + mask[y1 * mw + x1] * fx;
    top * (1.0 - fy) + bot * fy
}

/// Blend `generated` into `base` where the model changed the picture.
///
/// `user_mask`, when given, is an image whose bright areas mark where change is allowed; the
/// result never differs from `base` outside it.
pub fn composite_generated(
    base: &Raster,
    generated: &Raster,
    user_mask: Option<&Raster>,
    seed: u32,
) -> Result<Composite> {
    let aspect_base = base.w as f32 / base.h as f32;
    let aspect_gen = generated.w as f32 / generated.h as f32;
    if (aspect_base / aspect_gen - 1.0).abs() > 0.04 {
        return Err(Error::Invalid(format!(
            "model trả về ảnh khác tỉ lệ khung ({}×{} so với {}×{}), không thể ghép chính xác",
            generated.w, generated.h, base.w, base.h
        )));
    }

    // 1. Find the changed region on small copies.
    let base_small = base.fitted(WORK_LONG_EDGE)?;
    let (mw, mh) = (base_small.w, base_small.h);
    let gen_small = generated.resized(mw, mh)?;
    let b = oklab_planes(&base_small);
    let g = oklab_planes(&gen_small);
    let long = mw.max(mh) as f32;

    // Blur slightly so re-encoding noise and softened texture do not read as change.
    let blur = |p: &[f32]| filters::gaussian(p, mw, mh, 1.3);
    let (bl, ba, bb) = (blur(&b.c[0]), blur(&b.c[1]), blur(&b.c[2]));
    let (gl, ga, gb) = (blur(&g.c[0]), blur(&g.c[1]), blur(&g.c[2]));
    let n = mw * mh;
    let dist = |i: usize, off: (f32, f32, f32)| {
        let (dl, da, db) = (gl[i] - bl[i] - off.0, ga[i] - ba[i] - off.1, gb[i] - bb[i] - off.2);
        (dl * dl + da * da + db * db).sqrt()
    };
    // Global drift: the average difference over the half of the frame that changed least.
    let mut d0: Vec<f32> = (0..n).map(|i| dist(i, (0.0, 0.0, 0.0))).collect();
    let mut sorted = d0.clone();
    sorted.sort_by(|a, b| a.total_cmp(b));
    let median = sorted[n / 2];
    let (mut ol, mut oa, mut ob, mut cnt) = (0.0f64, 0.0f64, 0.0f64, 0u32);
    for i in 0..n {
        if d0[i] <= median {
            ol += (gl[i] - bl[i]) as f64;
            oa += (ga[i] - ba[i]) as f64;
            ob += (gb[i] - bb[i]) as f64;
            cnt += 1;
        }
    }
    let c = cnt.max(1) as f64;
    let drift = ((ol / c) as f32, (oa / c) as f32, (ob / c) as f32);
    for (i, d) in d0.iter_mut().enumerate() {
        *d = smoothstep(DIFF_LOW, DIFF_HIGH, dist(i, drift));
    }

    // Remove specks (open), then grow and feather so the blend covers edges, shadows and
    // reflections that belong to the new content.
    let (eroded, _) = filters::local_min_max(&d0, mw, mh);
    let (_, opened) = filters::local_min_max(&eroded, mw, mh);
    let grow = ((0.014 * long) as usize).max(2);
    let grown: Vec<f32> = filters::box_mean(&opened, mw, mh, grow).iter().map(|&v| smoothstep(0.03, 0.30, v)).collect();
    let mut mask = filters::gaussian(&grown, mw, mh, grow as f32 * 0.5);

    let mut note = String::new();
    if let Some(um) = user_mask {
        let um = um.resized(mw, mh)?;
        let (p, _) = um.region(0, mh);
        let allowed = filters::gaussian(&p.c[0], mw, mh, (0.006 * long).max(1.0));
        for (m, a) in mask.iter_mut().zip(&allowed) {
            *m *= smoothstep(0.05, 0.6, encode_srgb(*a));
        }
        note.push_str("Chỉ ghép trong vùng bạn đã tô. ");
    }

    let changed = mask.iter().filter(|&&m| m > 0.5).count() as f32 / n as f32 * 100.0;
    if changed < 0.03 {
        return Err(Error::Invalid(
            "model không tạo ra thay đổi nhìn thấy được (hoặc thay đổi nằm ngoài vùng cho phép). Hãy mô tả cụ thể hơn."
                .into(),
        ));
    }
    if changed > 85.0 && user_mask.is_none() {
        // The model redrew the whole frame (a new background, a restyle): there is no
        // untouched region to protect, so use its frame and say so.
        mask.fill(1.0);
        note.push_str(
            "Model đã vẽ lại gần như toàn bộ khung hình, nên kết quả dùng ảnh của model (độ phân giải và chi tiết phụ thuộc model). ",
        );
    } else {
        note.push_str(&format!("Chỉ {changed:.0}% khung hình lấy từ model; phần còn lại giữ nguyên điểm ảnh gốc. "));
    }

    // 2. Grain to add to the patch so it does not look cleaner than its surroundings.
    let sigma_base = noise_floor(&b.c[0], mw, mh);
    let sigma_gen = noise_floor(&g.c[0], mw, mh);
    let grain = (sigma_base * sigma_base - sigma_gen * sigma_gen).max(0.0).sqrt().min(0.03);

    // 3. Blend at full resolution, strip by strip, in linear light.
    let gen_full = generated.resized(base.w, base.h)?;
    let (w, h) = (base.w, base.h);
    let ch = if base.has_alpha() { 4 } else { 3 };
    let mut out = vec![0u8; w * h * ch];
    const BAND: usize = 256;
    let mut y = 0;
    while y < h {
        let y1 = (y + BAND).min(h);
        let (bp, alpha) = base.region(y, y1);
        let (gp, _) = gen_full.region(y, y1);
        out[y * w * ch..y1 * w * ch].par_chunks_mut(w * ch).enumerate().for_each(|(row, dst)| {
            let yy = y + row;
            let v = (yy as f32 + 0.5) / h as f32;
            for x in 0..w {
                let i = row * w + x;
                let m = sample_bilinear(&mask, mw, mh, (x as f32 + 0.5) / w as f32, v).clamp(0.0, 1.0);
                let (mut r, mut gg, mut bb2) = (bp.c[0][i], bp.c[1][i], bp.c[2][i]);
                if m > 0.002 {
                    // Undo the model's global colour drift, add matching grain, then mix.
                    let (l, a, b2) = linear_to_oklab(gp.c[0][i].max(0.0), gp.c[1][i].max(0.0), gp.c[2][i].max(0.0));
                    let nz = if grain > 0.0 { ops::grain_value(x as u32, yy as u32, seed) * grain } else { 0.0 };
                    let (gr, gg2, gb2) = oklab_to_linear((l - drift.0 + nz).max(0.0), a - drift.1, b2 - drift.2);
                    r += (gr.max(0.0) - r) * m;
                    gg += (gg2.max(0.0) - gg) * m;
                    bb2 += (gb2.max(0.0) - bb2) * m;
                }
                let q = |v: f32| (encode_srgb(v) * 255.0 + 0.5) as u8; // pixelift-allow: truncating-cast +0.5 rounds
                let o = &mut dst[x * ch..(x + 1) * ch];
                o[0] = q(r);
                o[1] = q(gg);
                o[2] = q(bb2);
                if ch == 4 {
                    o[3] = (alpha.as_ref().map_or(1.0, |a| a[i]).clamp(0.0, 1.0) * 255.0 + 0.5) as u8; // pixelift-allow: truncating-cast +0.5 rounds
                }
            }
        });
        y = y1;
    }
    if generated.long_edge() * 100 < base.long_edge() * 60 && changed <= 85.0 {
        note.push_str(&format!(
            "Vùng được vẽ thêm có độ phân giải gốc thấp hơn ảnh ({} px so với {} px cạnh dài) nên có thể mềm hơn xung quanh.",
            generated.long_edge(),
            base.long_edge()
        ));
    }
    Ok(Composite {
        raster: Raster { w, h, px: Pixels::U8 { data: out, ch } },
        changed_area_pct: changed,
        note: note.trim().to_string(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scene(w: usize, h: usize) -> Vec<u8> {
        let mut d = Vec::with_capacity(w * h * 3);
        for y in 0..h {
            for x in 0..w {
                let n = ((x * 31 + y * 17) % 7) as u8;
                d.extend_from_slice(&[60 + (x * 120 / w) as u8 + n, 90 + (y * 100 / h) as u8 + n, 140 + n]);
            }
        }
        d
    }

    fn raster(w: usize, h: usize, data: Vec<u8>) -> Raster {
        Raster { w, h, px: Pixels::U8 { data, ch: 3 } }
    }

    #[test]
    fn only_the_changed_region_is_replaced() {
        let (w, h) = (400usize, 300usize);
        let base = raster(w, h, scene(w, h));
        // "Model output": same scene, slightly drifted everywhere, plus a new dark object.
        let mut g = scene(w, h);
        for p in g.chunks_exact_mut(3) {
            p[0] = p[0].saturating_add(3);
            p[2] = p[2].saturating_sub(2);
        }
        for y in 100..200 {
            for x in 60..130 {
                g[(y * w + x) * 3..(y * w + x) * 3 + 3].copy_from_slice(&[20, 15, 25]);
            }
        }
        let generated = raster(w, h, g);
        let out = composite_generated(&base, &generated, None, 1).expect("composite");
        let Pixels::U8 { data: o, .. } = &out.raster.px else { unreachable!() };
        let Pixels::U8 { data: b, .. } = &base.px else { unreachable!() };
        // Far from the object: byte-identical to the original despite the model's drift.
        for (x, y) in [(300usize, 50usize), (350, 250), (250, 150), (10, 10)] {
            let i = (y * w + x) * 3;
            assert_eq!(&o[i..i + 3], &b[i..i + 3], "pixel ({x},{y}) should be untouched");
        }
        // Inside the object: taken from the model.
        let i = (150 * w + 95) * 3;
        assert!(o[i] < 60 && o[i + 1] < 60, "object pixel should be dark, got {:?}", &o[i..i + 3]);
        assert!(out.changed_area_pct > 3.0 && out.changed_area_pct < 20.0, "{}", out.changed_area_pct);
    }

    #[test]
    fn no_change_is_reported_as_an_error() {
        let (w, h) = (200usize, 150usize);
        let base = raster(w, h, scene(w, h));
        let same = raster(w, h, scene(w, h));
        assert!(composite_generated(&base, &same, None, 1).is_err());
    }

    #[test]
    fn user_mask_confines_the_edit() {
        let (w, h) = (300usize, 200usize);
        let base = raster(w, h, scene(w, h));
        let mut g = scene(w, h);
        // Two new objects; the mask allows only the left one.
        for (x0, x1) in [(30usize, 80usize), (200, 260)] {
            for y in 60..140 {
                for x in x0..x1 {
                    g[(y * w + x) * 3..(y * w + x) * 3 + 3].copy_from_slice(&[240, 30, 30]);
                }
            }
        }
        let mut m = vec![0u8; w * h * 3];
        for y in 40..160 {
            for x in 10..110 {
                m[(y * w + x) * 3..(y * w + x) * 3 + 3].copy_from_slice(&[255, 255, 255]);
            }
        }
        let out = composite_generated(&base, &raster(w, h, g), Some(&raster(w, h, m)), 1).expect("composite");
        let Pixels::U8 { data: o, .. } = &out.raster.px else { unreachable!() };
        let Pixels::U8 { data: b, .. } = &base.px else { unreachable!() };
        let right = (100 * w + 230) * 3;
        assert_eq!(&o[right..right + 3], &b[right..right + 3], "outside the mask must stay original");
        let left = (100 * w + 55) * 3;
        assert!(o[left] > 200, "inside the mask the new object should appear");
    }
}
