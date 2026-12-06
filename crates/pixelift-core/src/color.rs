//! Colour encodings used by the engine.
//!
//! The working space is linear-light sRGB primaries, f32, stored as three planes. Perceptual
//! decisions (tone curves, saturation, denoise, sharpening) run in Oklab, which is derived from
//! linear RGB by a matrix, a cube root and another matrix (Björn Ottosson, 2020).

use std::sync::OnceLock;

use rayon::prelude::*;

/// Which encoding the three planes of an image currently hold.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Space {
    /// Linear-light RGB with sRGB primaries.
    LinearRgb,
    /// Oklab: L in 0..1 for display-referred data, a and b around zero.
    Oklab,
}

/// Three f32 planes of equal size plus the encoding they are in.
#[derive(Clone, Debug)]
pub struct Planes {
    pub w: usize,
    pub h: usize,
    pub c: [Vec<f32>; 3],
    pub space: Space,
}

impl Planes {
    pub fn new(w: usize, h: usize, space: Space) -> Self {
        let n = w * h;
        Self { w, h, c: [vec![0.0; n], vec![0.0; n], vec![0.0; n]], space }
    }

    pub fn len(&self) -> usize {
        self.w * self.h
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Convert in place to the requested space. No-op when already there.
    pub fn to_space(&mut self, target: Space) {
        if self.space == target {
            return;
        }
        let [c0, c1, c2] = &mut self.c;
        let chunk = 16 * 1024;
        let f: fn(f32, f32, f32) -> (f32, f32, f32) = match target {
            Space::Oklab => linear_to_oklab,
            Space::LinearRgb => oklab_to_linear,
        };
        c0.par_chunks_mut(chunk).zip(c1.par_chunks_mut(chunk)).zip(c2.par_chunks_mut(chunk)).for_each(|((a, b), c)| {
            for i in 0..a.len() {
                let (x, y, z) = f(a[i], b[i], c[i]);
                a[i] = x;
                b[i] = y;
                c[i] = z;
            }
        });
        self.space = target;
    }
}

/// sRGB electro-optical transfer function: encoded 0..1 to linear 0..1.
#[inline]
pub fn srgb_eotf(v: f32) -> f32 {
    if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
}

/// Inverse of [`srgb_eotf`]: linear 0..1 to encoded 0..1.
#[inline]
pub fn srgb_oetf(v: f32) -> f32 {
    if v <= 0.003_130_8 { v * 12.92 } else { 1.055 * v.powf(1.0 / 2.4) - 0.055 }
}

/// Decode table for 8-bit sRGB samples.
pub fn lut_u8() -> &'static [f32; 256] {
    static LUT: OnceLock<[f32; 256]> = OnceLock::new();
    LUT.get_or_init(|| {
        let mut t = [0.0f32; 256];
        for (i, v) in t.iter_mut().enumerate() {
            *v = srgb_eotf(i as f32 / 255.0);
        }
        t
    })
}

/// Decode table for 16-bit sRGB samples.
pub fn lut_u16() -> &'static [f32] {
    static LUT: OnceLock<Vec<f32>> = OnceLock::new();
    LUT.get_or_init(|| (0..65536).map(|i| srgb_eotf(i as f32 / 65535.0)).collect())
}

const ENCODE_STEPS: usize = 16384;

/// Encode table: linear 0..1 to sRGB-encoded 0..1, sampled finely enough that linear
/// interpolation is exact to well under half an 8-bit level.
fn encode_lut() -> &'static [f32] {
    static LUT: OnceLock<Vec<f32>> = OnceLock::new();
    LUT.get_or_init(|| (0..=ENCODE_STEPS).map(|i| srgb_oetf(i as f32 / ENCODE_STEPS as f32)).collect())
}

/// Fast linear to sRGB-encoded conversion, clamping to 0..1.
#[inline]
pub fn encode_srgb(v: f32) -> f32 {
    // NaN fails both comparisons and falls through to 0.
    if !(v > 0.0) {
        return 0.0;
    }
    if v >= 1.0 {
        return 1.0;
    }
    let lut = encode_lut();
    let x = v * ENCODE_STEPS as f32;
    let i = x as usize;
    let f = x - i as f32;
    lut[i] + (lut[i + 1] - lut[i]) * f
}

/// Linear sRGB to Oklab.
#[inline]
pub fn linear_to_oklab(r: f32, g: f32, b: f32) -> (f32, f32, f32) {
    let l = 0.412_221_47 * r + 0.536_332_55 * g + 0.051_445_995 * b;
    let m = 0.211_903_5 * r + 0.680_699_5 * g + 0.107_396_96 * b;
    let s = 0.088_302_46 * r + 0.281_718_85 * g + 0.629_978_7 * b;
    let (l, m, s) = (l.cbrt(), m.cbrt(), s.cbrt());
    (
        0.210_454_26 * l + 0.793_617_8 * m - 0.004_072_047 * s,
        1.977_998_5 * l - 2.428_592_2 * m + 0.450_593_7 * s,
        0.025_904_037 * l + 0.782_771_77 * m - 0.808_675_77 * s,
    )
}

/// Oklab to linear sRGB.
#[inline]
pub fn oklab_to_linear(l: f32, a: f32, b: f32) -> (f32, f32, f32) {
    let l_ = l + 0.396_337_78 * a + 0.215_803_76 * b;
    let m_ = l - 0.105_561_346 * a - 0.063_854_17 * b;
    let s_ = l - 0.089_484_18 * a - 1.291_485_5 * b;
    let (l3, m3, s3) = (l_ * l_ * l_, m_ * m_ * m_, s_ * s_ * s_);
    (
        4.076_741_7 * l3 - 3.307_711_6 * m3 + 0.230_969_94 * s3,
        -1.268_438 * l3 + 2.609_757_4 * m3 - 0.341_319_38 * s3,
        -0.004_196_086_3 * l3 - 0.703_418_6 * m3 + 1.707_614_7 * s3,
    )
}

/// Relative luminance of linear sRGB.
#[inline]
pub fn luminance(r: f32, g: f32, b: f32) -> f32 {
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

/// Hermite smooth step between two edges; works with `e0 > e1` for a falling edge.
#[inline]
pub fn smoothstep(e0: f32, e1: f32, x: f32) -> f32 {
    let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn srgb_round_trip_is_exact_for_8_bit() {
        for i in 0..=255u32 {
            let lin = lut_u8()[i as usize];
            let back = (encode_srgb(lin) * 255.0 + 0.5) as u32;
            assert_eq!(back, i, "level {i}");
        }
    }

    #[test]
    fn oklab_reference_values() {
        // Reference pairs from Ottosson's Oklab post (white, and the sRGB primaries).
        let (l, a, b) = linear_to_oklab(1.0, 1.0, 1.0);
        assert!((l - 1.0).abs() < 1e-3 && a.abs() < 1e-3 && b.abs() < 1e-3);
        let (l, a, b) = linear_to_oklab(1.0, 0.0, 0.0);
        assert!((l - 0.628).abs() < 2e-3 && (a - 0.225).abs() < 2e-3 && (b - 0.126).abs() < 2e-3);
        let (l, a, b) = linear_to_oklab(0.0, 0.0, 1.0);
        assert!((l - 0.452).abs() < 2e-3 && (a + 0.032).abs() < 2e-3 && (b + 0.312).abs() < 2e-3);
    }

    #[test]
    fn oklab_round_trip() {
        for &(r, g, b) in &[(0.0, 0.0, 0.0), (0.18, 0.18, 0.18), (0.9, 0.1, 0.3), (0.02, 0.7, 0.5), (1.0, 1.0, 1.0)] {
            let (l, a, bb) = linear_to_oklab(r, g, b);
            let (r2, g2, b2) = oklab_to_linear(l, a, bb);
            assert!((r - r2).abs() < 1e-4 && (g - g2).abs() < 1e-4 && (b - b2).abs() < 1e-4);
        }
    }

    #[test]
    fn encode_handles_out_of_range_and_nan() {
        assert_eq!(encode_srgb(-1.0), 0.0);
        assert_eq!(encode_srgb(2.0), 1.0);
        assert_eq!(encode_srgb(f32::NAN), 0.0);
    }
}
