//! The edits built from the local models, shared by the desktop app and the CLI.

use pixelift_core::Raster;
use pixelift_core::inpaint;
use pixelift_core::layer::{self, Cutout};
use pixelift_core::matte::{Mask, Rect};

use crate::{Models, Result};

/// Long edge of frame-covering masks (a hole or a subject matte for the whole photo). Finer
/// detail comes from refining against the photo, not from storing a huge mask.
const MASK_LONG_EDGE: usize = 2048;

fn mask_size(w: usize, h: usize) -> (usize, usize) {
    let s = (MASK_LONG_EDGE as f32 / w.max(h) as f32).min(1.0);
    (((w as f32 * s).round() as usize).max(1), ((h as f32 * s).round() as usize).max(1))
}

/// Paste a rect-sized mask into an empty frame-covering mask.
fn frame_mask(sub: &Mask, rect: Rect, w: usize, h: usize) -> Mask {
    let (mw, mh) = mask_size(w, h);
    let mut out = Mask::filled(mw, mh, 0.0);
    let (sx, sy) = (mw as f32 / w as f32, mh as f32 / h as f32);
    let x0 = (rect.x0 as f32 * sx) as usize;
    let y0 = (rect.y0 as f32 * sy) as usize;
    let x1 = ((rect.x1 as f32 * sx).ceil() as usize).min(mw);
    let y1 = ((rect.y1 as f32 * sy).ceil() as usize).min(mh);
    for y in y0..y1 {
        for x in x0..x1 {
            let u = ((x as f32 + 0.5) / sx - rect.x0 as f32) / rect.w() as f32;
            let v = ((y as f32 + 0.5) / sy - rect.y0 as f32) / rect.h() as f32;
            if (0.0..=1.0).contains(&u) && (0.0..=1.0).contains(&v) {
                out.v[y * mw + x] = sub.sample(u, v);
            }
        }
    }
    out
}

/// The main subject of the whole photo, as a frame-covering mask.
pub fn subject_of(models: &Models, src: &Raster) -> Result<(Mask, &'static str)> {
    let rect = Rect::full(src.w, src.h);
    let (m, device) = models.subject_matte(src, rect)?;
    let (mw, mh) = mask_size(src.w, src.h);
    Ok((m.resized(mw, mh), device))
}

/// The object inside `bbox` (for example a box Claude drew round "the lamp post"), as a
/// frame-covering mask. The box is widened a little so the matting model sees the object whole.
pub fn object_in_box(models: &Models, src: &Raster, bbox: Rect) -> Result<(Mask, &'static str)> {
    let rect = bbox.grown(0.15, 8, src.w, src.h);
    let (m, device) = models.subject_matte(src, rect)?;
    // Only what lies inside the original box belongs to the object, and not a pole or rail
    // that merely runs through it.
    let mut m = m;
    pixelift_core::matte::drop_through_structures(&mut m, rect, bbox);
    for y in 0..m.h {
        for x in 0..m.w {
            let (fx, fy) = (rect.x0 + x, rect.y0 + y);
            if fx < bbox.x0 || fx >= bbox.x1 || fy < bbox.y0 || fy >= bbox.y1 {
                m.v[y * m.w + x] = 0.0;
            }
        }
    }
    Ok((frame_mask(&m, rect, src.w, src.h), device))
}

/// The object inside `bbox` and the shadow it casts: what to remove when the person asks to
/// remove that object.
pub fn removal_mask(models: &Models, src: &Raster, bbox: Rect) -> Result<(Mask, &'static str)> {
    let (m, device) = object_in_box(models, src, bbox)?;
    Ok((pixelift_core::matte::with_cast_shadow(src, &m)?, device))
}

/// Cut the subject out of a reference photo (inside `bbox`, or the whole photo).
pub fn cut_subject(models: &Models, reference: &Raster, bbox: Option<Rect>) -> Result<(Cutout, &'static str)> {
    let rect = bbox.map(|b| b.grown(0.06, 4, reference.w, reference.h)).unwrap_or(Rect::full(reference.w, reference.h));
    let (m, device) = models.subject_matte(reference, rect)?;
    Ok((Cutout::extract(reference, rect, &m)?, device))
}

/// Remove what `hole` (frame-covering, 1 = remove) marks. Separate areas are filled one window
/// at a time, so two small objects far apart are each filled at full detail.
pub fn remove(models: &Models, base: &Raster, hole: &Mask, seed: u32) -> Result<(Raster, String, &'static str)> {
    const SIZE: usize = 512;
    let (w, h) = (base.w, base.h);
    let mut current = base.clone();
    let mut notes = Vec::new();
    let mut device = "CPU";
    let mut remaining = hole.clone();
    for round in 0..8u32 {
        let region = remaining.largest_region();
        let Some(r) = region.bbox(0.5) else { break };
        let (sx, sy) = (w as f32 / region.w as f32, h as f32 / region.h as f32);
        let rect = Rect {
            x0: (r.x0 as f32 * sx) as usize,
            y0: (r.y0 as f32 * sy) as usize,
            x1: ((r.x1 as f32 * sx).ceil() as usize).min(w),
            y1: ((r.y1 as f32 * sy).ceil() as usize).min(h),
        };
        let win = inpaint::window(rect, w, h, SIZE);
        crate::trace(&format!(
            "remove round {round}: hole {rect:?}, window {win:?}, scale {:.2}",
            win.w().max(win.h()) as f32 / SIZE as f32
        ));
        let in_win = inpaint::hole_in_window(&region, win, w, h);
        let (rgb, m) = inpaint::model_input(&current, win, &in_win, SIZE)?;
        let (patch, d) = models.fill(&rgb, &m)?;
        device = d;
        let (next, note) = inpaint::blend(&current, win, &patch, SIZE, &in_win, seed.wrapping_add(round))?;
        current = next;
        if !note.is_empty() && !notes.contains(&note) {
            notes.push(note);
        }
        for (v, &k) in remaining.v.iter_mut().zip(&region.v) {
            if k > 0.5 {
                *v = 0.0;
            }
        }
        if remaining.coverage() < 1e-5 {
            break;
        }
    }
    Ok((current, notes.join(" "), device))
}

/// A new background behind the photo's main subject.
pub fn replace_background(
    models: &Models,
    base: &Raster,
    background: &Raster,
    harmonize: f32,
    seed: u32,
) -> Result<(Raster, &'static str)> {
    let (m, device) = subject_of(models, base)?;
    Ok((layer::replace_background(base, &m, background, harmonize, seed)?, device))
}

/// The photo with its background blurred, and the subject matte it used, so the blur can be
/// changed later without running the matting model again.
pub fn blur_background(models: &Models, base: &Raster, amount: f32, seed: u32) -> Result<(Raster, Mask, &'static str)> {
    let (m, device) = subject_of(models, base)?;
    Ok((layer::blur_background(base, &m, amount, seed)?, m, device))
}

pub fn transparent_background(models: &Models, base: &Raster, seed: u32) -> Result<(Raster, &'static str)> {
    let (m, device) = subject_of(models, base)?;
    Ok((layer::transparent_background(base, &m, seed)?, device))
}
