//! Rendering a recipe.
//!
//! [`render`] runs the active steps on a block of linear pixels. [`render_raster`] renders a
//! whole raster in horizontal strips, each carrying enough real rows above and below for every
//! neighbourhood operation to be exact, so memory stays bounded for large photographs and the
//! result is the same as rendering the image in one piece.

use rayon::prelude::*;

use crate::color::{Planes, Space, encode_srgb};
use crate::ops::{self, Ctx};
use crate::recipe::{Recipe, Step};
use crate::source::Raster;

/// Active steps in processing order (by stage, not by their order in the recipe).
fn ordered(recipe: &Recipe) -> Vec<&Step> {
    let schema = ops::schema();
    let stage = |s: &Step| schema.iter().find(|o| o.op == s.op).map_or(u8::MAX, |o| o.stage);
    let mut steps: Vec<&Step> = recipe.steps.iter().filter(|s| ops::is_active(s)).collect();
    steps.sort_by_key(|s| stage(s));
    steps
}

/// Rows of context needed above and below a strip for this recipe.
pub fn total_pad(recipe: &Recipe, long_edge: f32) -> usize {
    recipe.steps.iter().map(|s| ops::pad(s, long_edge)).sum()
}

/// Apply the recipe to linear RGB planes. Returns linear RGB.
pub fn render(mut img: Planes, recipe: &Recipe, ctx: Ctx) -> Planes {
    for step in ordered(recipe) {
        ops::apply(&mut img, step, ctx);
    }
    img.to_space(Space::LinearRgb);
    img
}

/// Quantise linear planes to interleaved RGBA8 (sRGB-encoded, straight alpha).
///
/// `dither_seed` adds triangular noise of less than one level before rounding, which removes
/// banding in smooth gradients after tone changes. Pass `None` for an untouched image so the
/// original 8-bit values come back exactly.
pub fn quantize_rgba8(
    img: &Planes,
    alpha: Option<&[f32]>,
    out: &mut [u8],
    x0: usize,
    y0: usize,
    dither_seed: Option<u32>,
) {
    let w = img.w;
    out.par_chunks_mut(w * 4).enumerate().for_each(|(y, row)| {
        for x in 0..w {
            let i = y * w + x;
            let d = dither_seed.map_or(0.0, |s| ops::dither_noise((x + x0) as u32, (y + y0) as u32, s));
            let q = |v: f32| (encode_srgb(v) * 255.0 + 0.5 + d).clamp(0.0, 255.0) as u8; // pixelift-allow: truncating-cast +0.5 rounds
            let o = &mut row[x * 4..x * 4 + 4];
            o[0] = q(img.c[0][i]);
            o[1] = q(img.c[1][i]);
            o[2] = q(img.c[2][i]);
            o[3] = alpha.map_or(255, |a| (a[i].clamp(0.0, 1.0) * 255.0 + 0.5) as u8); // pixelift-allow: truncating-cast +0.5 rounds
        }
    });
}

/// Upper bound on working memory for one strip, in bytes.
const STRIP_BUDGET: usize = 420 * 1024 * 1024;
/// Rough bytes per pixel while a strip is being processed (planes, a blend copy, filter temporaries).
const BYTES_PER_PIXEL: usize = 84;

/// Render a whole raster to RGBA8. `progress(done_rows, total_rows)` is called after each strip
/// and may return `false` to cancel, in which case `None` is returned.
pub fn render_raster(
    raster: &Raster,
    recipe: &Recipe,
    mut progress: impl FnMut(usize, usize) -> bool,
) -> Option<Vec<u8>> {
    render_raster_with_strip(raster, recipe, None, &mut progress)
}

/// As [`render_raster`], with the strip height forced (used by tests to prove strip equivalence).
pub fn render_raster_with_strip(
    raster: &Raster,
    recipe: &Recipe,
    force_rows: Option<usize>,
    progress: &mut dyn FnMut(usize, usize) -> bool,
) -> Option<Vec<u8>> {
    let (w, h) = (raster.w, raster.h);
    let long_edge = raster.long_edge() as f32;
    let pad = total_pad(recipe, long_edge);
    let dither = (!recipe.is_identity()).then_some(recipe.seed);
    let mut out = vec![0u8; w * h * 4];

    let rows_in_budget = (STRIP_BUDGET / (w.max(1) * BYTES_PER_PIXEL)).max(1);
    let core = force_rows.unwrap_or_else(|| {
        if h + 2 * pad <= rows_in_budget {
            h // the whole image fits: one strip, no padding work
        } else {
            rows_in_budget.saturating_sub(2 * pad).max(64)
        }
    });

    let mut y = 0;
    while y < h {
        let y1 = (y + core).min(h);
        let (top, bottom) = (y.saturating_sub(pad), (y1 + pad).min(h));
        let (planes, alpha) = raster.region(top, bottom);
        let ctx = Ctx { long_edge, x0: 0, y0: top, seed: recipe.seed };
        let rendered = render(planes, recipe, ctx);
        // Keep only the core rows of the strip.
        let skip = (y - top) * w;
        let take = (y1 - y) * w;
        let core_planes = Planes {
            w,
            h: y1 - y,
            c: [
                rendered.c[0][skip..skip + take].to_vec(),
                rendered.c[1][skip..skip + take].to_vec(),
                rendered.c[2][skip..skip + take].to_vec(),
            ],
            space: Space::LinearRgb,
        };
        let core_alpha = alpha.as_ref().map(|a| &a[skip..skip + take]);
        quantize_rgba8(&core_planes, core_alpha, &mut out[y * w * 4..y1 * w * 4], 0, y, dither);
        y = y1;
        if !progress(y, h) {
            return None;
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::source::Pixels;

    fn photo_like(w: usize, h: usize) -> Raster {
        let mut data = Vec::with_capacity(w * h * 3);
        for y in 0..h {
            for x in 0..w {
                let n = ((x * 7919 + y * 104_729) % 13) as f32;
                let edge = if x > w / 2 { 60.0 } else { 0.0 };
                let r = (30.0 + 150.0 * x as f32 / w as f32 + n + edge).min(255.0);
                let g = (40.0 + 120.0 * y as f32 / h as f32 + n).min(255.0);
                let b = (200.0 - 150.0 * x as f32 / w as f32 + n).clamp(0.0, 255.0);
                data.extend_from_slice(&[r as u8, g as u8, b as u8]);
            }
        }
        Raster { w, h, px: Pixels::U8 { data, ch: 3 } }
    }

    fn busy_recipe() -> Recipe {
        let json = r#"{"seed":5,"steps":[
            {"op":"denoise","params":{"luma":0.3,"chroma":0.6}},
            {"op":"levels","params":{"black":0.02,"white":0.05}},
            {"op":"white_balance","params":{"temp":0.1,"tint":-0.05}},
            {"op":"exposure","params":{"ev":0.4}},
            {"op":"highlights","params":{"amount":-0.3}},
            {"op":"shadows","params":{"amount":0.3}},
            {"op":"contrast","params":{"amount":0.15}},
            {"op":"vibrance","params":{"amount":0.2}},
            {"op":"clarity","params":{"amount":0.15}},
            {"op":"sharpen","params":{"amount":0.4,"radius":1.2}},
            {"op":"grain","params":{"amount":0.3,"size":1.0},"strength":0.8}
        ]}"#;
        serde_json::from_str::<Recipe>(json).expect("recipe").canonical().0
    }

    #[test]
    fn neutral_recipe_returns_source_pixels_exactly() {
        let r = photo_like(50, 40);
        let out = render_raster(&r, &Recipe::neutral(3), |_, _| true).expect("render");
        let Pixels::U8 { data, .. } = &r.px else { unreachable!() };
        for (o, s) in out.chunks_exact(4).zip(data.chunks_exact(3)) {
            assert_eq!(&o[..3], s);
            assert_eq!(o[3], 255);
        }
    }

    #[test]
    fn strips_match_whole_image() {
        let r = photo_like(96, 160);
        let recipe = busy_recipe();
        let whole = render_raster_with_strip(&r, &recipe, Some(160), &mut |_, _| true).expect("whole");
        let strips = render_raster_with_strip(&r, &recipe, Some(23), &mut |_, _| true).expect("strips");
        let max_diff = whole.iter().zip(&strips).map(|(a, b)| (*a as i16 - *b as i16).abs()).max().unwrap_or(0);
        assert!(max_diff <= 1, "strip rendering differs from whole-image rendering by {max_diff} levels");
    }

    #[test]
    fn rendering_is_deterministic() {
        let r = photo_like(64, 48);
        let recipe = busy_recipe();
        let a = render_raster(&r, &recipe, |_, _| true).expect("a");
        let b = render_raster(&r, &recipe, |_, _| true).expect("b");
        assert_eq!(a, b);
    }

    #[test]
    fn cancel_stops_rendering() {
        let r = photo_like(32, 200);
        let out = render_raster_with_strip(&r, &busy_recipe(), Some(10), &mut |_, _| false);
        assert!(out.is_none());
    }
}
