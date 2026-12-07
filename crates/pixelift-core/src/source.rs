//! Decoding, the in-memory raster, and resampling.
//!
//! The single decode entry point is [`load`]. It applies EXIF orientation once, converts
//! pixels with a non-sRGB ICC profile to sRGB, and keeps EXIF for export. Everything after
//! that works on a [`Raster`], which hands out linear-light f32 strips on demand so a large
//! photo is never held as several full-size float copies.

use std::collections::BTreeMap;
use std::io::Cursor;
use std::path::Path;

use image::{DynamicImage, ImageDecoder, ImageReader, Rgba32FImage, imageops};
use rayon::prelude::*;
use serde::Serialize;

use crate::color::{Planes, Space, lut_u8, lut_u16};
use crate::error::{Error, Result};

/// Stored pixels. Integer variants are sRGB-encoded and interleaved; `Lin` is linear planes.
#[derive(Clone)]
pub enum Pixels {
    U8 { data: Vec<u8>, ch: usize },
    U16 { data: Vec<u16>, ch: usize },
    Lin { planes: Planes, alpha: Option<Vec<f32>> },
}

#[derive(Clone)]
pub struct Raster {
    pub w: usize,
    pub h: usize,
    pub px: Pixels,
}

impl Raster {
    pub fn long_edge(&self) -> usize {
        self.w.max(self.h)
    }

    pub fn has_alpha(&self) -> bool {
        match &self.px {
            Pixels::U8 { ch, .. } | Pixels::U16 { ch, .. } => *ch == 4,
            Pixels::Lin { alpha, .. } => alpha.is_some(),
        }
    }

    pub fn bit_depth(&self) -> u8 {
        match &self.px {
            Pixels::U8 { .. } => 8,
            Pixels::U16 { .. } => 16,
            Pixels::Lin { .. } => 32,
        }
    }

    pub fn from_dynamic(img: DynamicImage) -> Raster {
        let (w, h) = (img.width() as usize, img.height() as usize);
        let alpha = img.color().has_alpha();
        let deep = matches!(
            img,
            DynamicImage::ImageLuma16(_)
                | DynamicImage::ImageLumaA16(_)
                | DynamicImage::ImageRgb16(_)
                | DynamicImage::ImageRgba16(_)
                | DynamicImage::ImageRgb32F(_)
                | DynamicImage::ImageRgba32F(_)
        );
        let px = match (deep, alpha) {
            (false, false) => Pixels::U8 { data: img.into_rgb8().into_raw(), ch: 3 }, // pixelift-allow: drops-depth-or-alpha source is 8-bit without alpha
            (false, true) => Pixels::U8 { data: img.into_rgba8().into_raw(), ch: 4 }, // pixelift-allow: drops-depth-or-alpha source is 8-bit
            (true, false) => Pixels::U16 { data: img.into_rgb16().into_raw(), ch: 3 },
            (true, true) => Pixels::U16 { data: img.into_rgba16().into_raw(), ch: 4 },
        };
        Raster { w, h, px }
    }

    /// Rows `y0..y1` at full width as linear RGB planes plus straight alpha.
    pub fn region(&self, y0: usize, y1: usize) -> (Planes, Option<Vec<f32>>) {
        let (w, rows) = (self.w, y1 - y0);
        let mut out = Planes::new(w, rows, Space::LinearRgb);
        let mut alpha = self.has_alpha().then(|| vec![1.0f32; w * rows]);
        match &self.px {
            Pixels::U8 { data, ch } => {
                let lut = lut_u8();
                let src = &data[y0 * w * ch..y1 * w * ch];
                let [r, g, b] = &mut out.c;
                r.par_chunks_mut(w)
                    .zip(g.par_chunks_mut(w))
                    .zip(b.par_chunks_mut(w))
                    .zip(src.par_chunks(w * ch))
                    .for_each(|(((r, g), b), s)| {
                        for (x, p) in s.chunks_exact(*ch).enumerate() {
                            r[x] = lut[p[0] as usize];
                            g[x] = lut[p[1] as usize];
                            b[x] = lut[p[2] as usize];
                        }
                    });
                if let Some(a) = alpha.as_mut() {
                    for (a, p) in a.iter_mut().zip(src.chunks_exact(*ch)) {
                        *a = p[3] as f32 / 255.0;
                    }
                }
            }
            Pixels::U16 { data, ch } => {
                let lut = lut_u16();
                let src = &data[y0 * w * ch..y1 * w * ch];
                let [r, g, b] = &mut out.c;
                r.par_chunks_mut(w)
                    .zip(g.par_chunks_mut(w))
                    .zip(b.par_chunks_mut(w))
                    .zip(src.par_chunks(w * ch))
                    .for_each(|(((r, g), b), s)| {
                        for (x, p) in s.chunks_exact(*ch).enumerate() {
                            r[x] = lut[p[0] as usize];
                            g[x] = lut[p[1] as usize];
                            b[x] = lut[p[2] as usize];
                        }
                    });
                if let Some(a) = alpha.as_mut() {
                    for (a, p) in a.iter_mut().zip(src.chunks_exact(*ch)) {
                        *a = p[3] as f32 / 65535.0;
                    }
                }
            }
            Pixels::Lin { planes, alpha: src_alpha } => {
                for i in 0..3 {
                    out.c[i].copy_from_slice(&planes.c[i][y0 * w..y1 * w]);
                }
                if let (Some(a), Some(s)) = (alpha.as_mut(), src_alpha) {
                    a.copy_from_slice(&s[y0 * w..y1 * w]);
                }
            }
        }
        (out, alpha)
    }

    /// Resample to a new size in linear light with premultiplied alpha.
    ///
    /// Large reductions first average whole blocks strip by strip (cheap, bounded memory),
    /// then a Catmull-Rom/Lanczos pass reaches the exact size.
    pub fn resized(&self, tw: usize, th: usize) -> Result<Raster> {
        if tw == 0 || th == 0 {
            return Err(Error::Invalid("kích thước đích bằng 0".into()));
        }
        if tw == self.w && th == self.h {
            return Ok(self.clone());
        }
        let k = (self.w / tw).min(self.h / th).max(1);
        let (bw, bh) = (self.w.div_ceil(k), self.h.div_ceil(k));
        // Box-averaged, premultiplied RGBA at (bw, bh).
        let mut buf = vec![0.0f32; bw * bh * 4];
        let has_alpha = self.has_alpha();
        let band = 64usize.max(k); // source rows per pass, multiple of k
        let band = band / k * k;
        let mut y = 0;
        while y < self.h {
            let y1 = (y + band).min(self.h);
            let (p, a) = self.region(y, y1);
            let out_rows = (y1 - y).div_ceil(k);
            let dst = &mut buf[(y / k) * bw * 4..(y / k + out_rows) * bw * 4];
            dst.par_chunks_mut(bw * 4).enumerate().for_each(|(by, row)| {
                for bx in 0..bw {
                    let (mut r, mut g, mut b, mut al, mut n) = (0.0f32, 0.0f32, 0.0f32, 0.0f32, 0.0f32);
                    for yy in by * k..((by + 1) * k).min(y1 - y) {
                        for xx in bx * k..((bx + 1) * k).min(self.w) {
                            let i = yy * self.w + xx;
                            let av = a.as_ref().map_or(1.0, |a| a[i]);
                            r += p.c[0][i] * av;
                            g += p.c[1][i] * av;
                            b += p.c[2][i] * av;
                            al += av;
                            n += 1.0;
                        }
                    }
                    let inv = 1.0 / n.max(1.0);
                    row[bx * 4..bx * 4 + 4].copy_from_slice(&[r * inv, g * inv, b * inv, al * inv]);
                }
            });
            y = y1;
        }
        let buf = if bw == tw && bh == th {
            buf
        } else {
            let img = Rgba32FImage::from_raw(bw as u32, bh as u32, buf)
                .ok_or_else(|| Error::InvalidImage("bộ đệm thay đổi kích thước không khớp".into()))?;
            let filter = if tw > bw { imageops::FilterType::Lanczos3 } else { imageops::FilterType::CatmullRom };
            imageops::resize(&img, tw as u32, th as u32, filter).into_raw()
        };
        let mut planes = Planes::new(tw, th, Space::LinearRgb);
        let mut alpha = has_alpha.then(|| vec![1.0f32; tw * th]);
        for (i, p) in buf.chunks_exact(4).enumerate() {
            let a = p[3].clamp(0.0, 1.0);
            let inv = if a > 1e-5 { 1.0 / a } else { 0.0 };
            // Ringing from the resampling kernel can dip below zero; clamp to a valid colour.
            planes.c[0][i] = (p[0] * inv).max(0.0);
            planes.c[1][i] = (p[1] * inv).max(0.0);
            planes.c[2][i] = (p[2] * inv).max(0.0);
            if let Some(al) = alpha.as_mut() {
                al[i] = a;
            }
        }
        Ok(Raster { w: tw, h: th, px: Pixels::Lin { planes, alpha } })
    }

    /// The rectangle `x0..x1` × `y0..y1` as linear RGB planes plus straight alpha.
    pub fn rect(&self, x0: usize, y0: usize, x1: usize, y1: usize) -> (Planes, Option<Vec<f32>>) {
        let (full, alpha) = self.region(y0, y1);
        if x0 == 0 && x1 == self.w {
            return (full, alpha);
        }
        let (w, rw, rows) = (self.w, x1 - x0, y1 - y0);
        let mut out = Planes::new(rw, rows, Space::LinearRgb);
        for (dst, src) in out.c.iter_mut().zip(&full.c) {
            for y in 0..rows {
                dst[y * rw..(y + 1) * rw].copy_from_slice(&src[y * w + x0..y * w + x1]);
            }
        }
        let alpha = alpha.map(|a| {
            let mut o = vec![0.0f32; rw * rows];
            for y in 0..rows {
                o[y * rw..(y + 1) * rw].copy_from_slice(&a[y * w + x0..y * w + x1]);
            }
            o
        });
        (out, alpha)
    }

    /// A copy in which the rectangle at (`x0`, `y0`) holds `planes` (linear RGB). Every pixel
    /// outside the rectangle is identical to `self`. With `alpha`, the result carries an alpha
    /// channel (added if `self` had none); without it, alpha is kept as it was. The pixel type is
    /// kept: 8-bit stays 8-bit (rounded with seeded dither so smooth shadows do not band), 16-bit
    /// stays 16-bit, float stays float.
    pub fn with_rect(&self, x0: usize, y0: usize, planes: &Planes, alpha: Option<&[f32]>, seed: u32) -> Raster {
        let (rw, rh) = (planes.w, planes.h);
        let mut out = if alpha.is_some() { self.with_alpha_channel() } else { self.clone() };
        let w = out.w;
        let q8 = |v: f32, x: usize, y: usize| {
            let d = crate::ops::dither_noise(x as u32, y as u32, seed);
            (crate::color::encode_srgb(v) * 255.0 + 0.5 + d).clamp(0.0, 255.0) as u8 // pixelift-allow: truncating-cast +0.5 rounds
        };
        let q16 = |v: f32| (crate::color::encode_srgb(v) * 65535.0 + 0.5) as u16; // pixelift-allow: truncating-cast +0.5 rounds
        match &mut out.px {
            Pixels::U8 { data, ch } => {
                let ch = *ch;
                data.par_chunks_mut(w * ch).enumerate().skip(y0).take(rh).for_each(|(y, row)| {
                    let ry = y - y0;
                    for rx in 0..rw {
                        let (x, i) = (x0 + rx, ry * rw + rx);
                        let p = &mut row[x * ch..(x + 1) * ch];
                        p[0] = q8(planes.c[0][i], x, y);
                        p[1] = q8(planes.c[1][i], x, y.wrapping_add(7919));
                        p[2] = q8(planes.c[2][i], x, y.wrapping_add(15_887));
                        if let (Some(a), 4) = (alpha, ch) {
                            p[3] = (a[i].clamp(0.0, 1.0) * 255.0 + 0.5) as u8; // pixelift-allow: truncating-cast +0.5 rounds
                        }
                    }
                });
            }
            Pixels::U16 { data, ch } => {
                let ch = *ch;
                data.par_chunks_mut(w * ch).enumerate().skip(y0).take(rh).for_each(|(y, row)| {
                    let ry = y - y0;
                    for rx in 0..rw {
                        let (x, i) = (x0 + rx, ry * rw + rx);
                        let p = &mut row[x * ch..(x + 1) * ch];
                        p[0] = q16(planes.c[0][i]);
                        p[1] = q16(planes.c[1][i]);
                        p[2] = q16(planes.c[2][i]);
                        if let (Some(a), 4) = (alpha, ch) {
                            p[3] = (a[i].clamp(0.0, 1.0) * 65535.0 + 0.5) as u16; // pixelift-allow: truncating-cast +0.5 rounds
                        }
                    }
                });
            }
            Pixels::Lin { planes: dst, alpha: dst_alpha } => {
                for y in 0..rh {
                    let (d, s) = ((y0 + y) * w + x0, y * rw);
                    for c in 0..3 {
                        dst.c[c][d..d + rw].copy_from_slice(&planes.c[c][s..s + rw]);
                    }
                    if let (Some(a), Some(da)) = (alpha, dst_alpha.as_mut()) {
                        da[d..d + rw].copy_from_slice(&a[s..s + rw]);
                    }
                }
            }
        }
        out
    }

    /// The same pixels with an alpha channel (opaque where there was none).
    pub fn with_alpha_channel(&self) -> Raster {
        if self.has_alpha() {
            return self.clone();
        }
        let px = match &self.px {
            Pixels::U8 { data, .. } => {
                Pixels::U8 { data: data.chunks_exact(3).flat_map(|p| [p[0], p[1], p[2], 255]).collect(), ch: 4 }
            }
            Pixels::U16 { data, .. } => {
                Pixels::U16 { data: data.chunks_exact(3).flat_map(|p| [p[0], p[1], p[2], 65535]).collect(), ch: 4 }
            }
            Pixels::Lin { planes, .. } => {
                Pixels::Lin { planes: planes.clone(), alpha: Some(vec![1.0; self.w * self.h]) }
            }
        };
        Raster { w: self.w, h: self.h, px }
    }

    /// Fit inside `max_long` on the long edge, never enlarging.
    pub fn fitted(&self, max_long: usize) -> Result<Raster> {
        let long = self.long_edge();
        if long <= max_long {
            return self.resized(self.w, self.h);
        }
        let s = max_long as f64 / long as f64;
        self.resized(((self.w as f64 * s).round() as usize).max(1), ((self.h as f64 * s).round() as usize).max(1))
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct SourceInfo {
    pub path: String,
    pub file_name: String,
    pub format: String,
    pub width: usize,
    pub height: usize,
    pub bit_depth: u8,
    /// Description of the embedded profile, if there was one.
    pub icc: Option<String>,
    pub has_alpha: bool,
    pub exif: BTreeMap<String, String>,
}

/// A decoded file: pixels in sRGB, oriented upright, plus what export needs to carry over.
#[derive(Clone)]
pub struct Source {
    pub raster: Raster,
    /// Profile to embed on export. `None` when the file had none (sRGB is assumed).
    pub icc_out: Option<Vec<u8>>,
    /// Raw EXIF (TIFF structure) with orientation already reset to "upright".
    pub exif: Option<Vec<u8>>,
    pub info: SourceInfo,
}

/// Decode a file. This is the only place that reads image files.
pub fn load(path: &Path) -> Result<Source> {
    // pixelift-allow: decode-without-metadata this IS the decode entry point; orientation and ICC are handled below
    let reader = ImageReader::open(path)?.with_guessed_format()?;
    let format = reader.format().map(|f| format!("{f:?}").to_uppercase()).unwrap_or_else(|| "?".into());
    let mut decoder = reader.into_decoder()?;
    let orientation = decoder.orientation().unwrap_or(image::metadata::Orientation::NoTransforms);
    let icc = decoder.icc_profile().unwrap_or(None).filter(|p| !p.is_empty());
    let mut exif = decoder.exif_metadata().unwrap_or(None).filter(|e| e.len() > 8);
    let mut img = DynamicImage::from_decoder(decoder)?;
    img.apply_orientation(orientation);
    if let Some(e) = exif.as_mut() {
        reset_exif_orientation(e);
    }
    let mut raster = Raster::from_dynamic(img);
    if raster.w == 0 || raster.h == 0 {
        return Err(Error::InvalidImage("ảnh rỗng".into()));
    }

    let (icc_name, icc_out) = match &icc {
        None => (None, None),
        Some(bytes) => convert_to_srgb(&mut raster, bytes),
    };

    let info = SourceInfo {
        path: path.to_string_lossy().into_owned(),
        file_name: path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
        format,
        width: raster.w,
        height: raster.h,
        bit_depth: raster.bit_depth(),
        icc: icc_name,
        has_alpha: raster.has_alpha(),
        exif: exif.as_deref().map(exif_summary).unwrap_or_default(),
    };
    Ok(Source { raster, icc_out, exif, info })
}

/// Decode an in-memory image (used for model outputs and reference images).
pub fn load_bytes(bytes: &[u8]) -> Result<Raster> {
    let reader = ImageReader::new(Cursor::new(bytes)).with_guessed_format()?;
    let mut decoder = reader.into_decoder()?;
    let orientation = decoder.orientation().unwrap_or(image::metadata::Orientation::NoTransforms);
    let icc = decoder.icc_profile().unwrap_or(None).filter(|p| !p.is_empty());
    let mut img = DynamicImage::from_decoder(decoder)?;
    img.apply_orientation(orientation);
    let mut raster = Raster::from_dynamic(img);
    if let Some(bytes) = icc {
        convert_to_srgb(&mut raster, &bytes);
    }
    Ok(raster)
}

/// Convert pixels from an embedded profile to sRGB in place.
/// Returns the profile's name and the profile bytes to embed on export.
fn convert_to_srgb(raster: &mut Raster, icc: &[u8]) -> (Option<String>, Option<Vec<u8>>) {
    use moxcms::{ColorProfile, Layout, TransformOptions};
    let Ok(profile) = ColorProfile::new_from_slice(icc) else {
        // Unreadable profile: keep the pixels, treat as sRGB, do not re-embed a broken profile.
        return (Some("không đọc được (coi như sRGB)".into()), None);
    };
    let name = profile_name(&profile);
    let srgb = ColorProfile::new_srgb();
    let srgb_bytes = srgb.encode().ok();
    if name.to_lowercase().contains("srgb") {
        return (Some(name), Some(icc.to_vec()));
    }
    let converted = match &mut raster.px {
        Pixels::U8 { data, ch } => {
            let layout = if *ch == 4 { Layout::Rgba } else { Layout::Rgb };
            profile.create_transform_8bit(layout, &srgb, layout, TransformOptions::default()).ok().and_then(|t| {
                let mut out = vec![0u8; data.len()];
                t.transform(data, &mut out).ok().map(|_| *data = out)
            })
        }
        Pixels::U16 { data, ch } => {
            let layout = if *ch == 4 { Layout::Rgba } else { Layout::Rgb };
            profile.create_transform_16bit(layout, &srgb, layout, TransformOptions::default()).ok().and_then(|t| {
                let mut out = vec![0u16; data.len()];
                t.transform(data, &mut out).ok().map(|_| *data = out)
            })
        }
        Pixels::Lin { .. } => None,
    };
    match converted {
        Some(()) => (Some(format!("{name} → sRGB")), srgb_bytes),
        // Conversion unavailable (for example a CMYK or grey profile on RGB data): keep the
        // original profile attached so colour-managed viewers still show it correctly.
        None => (Some(format!("{name} (giữ nguyên)")), Some(icc.to_vec())),
    }
}

fn profile_name(p: &moxcms::ColorProfile) -> String {
    use moxcms::ProfileText;
    let text = match &p.description {
        Some(ProfileText::PlainString(s)) => s.clone(),
        Some(ProfileText::Localizable(v)) => v.first().map(|l| l.value.clone()).unwrap_or_default(),
        Some(ProfileText::Description(d)) => d.ascii_string.clone(),
        None => String::new(),
    };
    let text = text.trim_matches(char::from(0)).trim().to_string();
    if text.is_empty() { "hồ sơ màu không tên".into() } else { text }
}

/// Set the EXIF Orientation tag (0x0112) in IFD0 to 1, because the pixels are now upright.
pub fn reset_exif_orientation(exif: &mut [u8]) {
    if exif.len() < 8 {
        return;
    }
    let le = match &exif[0..2] {
        b"II" => true,
        b"MM" => false,
        _ => return,
    };
    let u16_at = |b: &[u8], o: usize| {
        if le { u16::from_le_bytes([b[o], b[o + 1]]) } else { u16::from_be_bytes([b[o], b[o + 1]]) }
    };
    let u32_at = |b: &[u8], o: usize| {
        let a = [b[o], b[o + 1], b[o + 2], b[o + 3]];
        if le { u32::from_le_bytes(a) } else { u32::from_be_bytes(a) }
    };
    let ifd = u32_at(exif, 4) as usize;
    if ifd + 2 > exif.len() {
        return;
    }
    let n = u16_at(exif, ifd) as usize;
    for i in 0..n {
        let e = ifd + 2 + i * 12;
        if e + 12 > exif.len() {
            return;
        }
        if u16_at(exif, e) == 0x0112 {
            let v = if le { 1u16.to_le_bytes() } else { 1u16.to_be_bytes() };
            exif[e + 8] = v[0];
            exif[e + 9] = v[1];
            return;
        }
    }
}

fn exif_summary(raw: &[u8]) -> BTreeMap<String, String> {
    use exif::{In, Tag};
    let mut out = BTreeMap::new();
    let Ok(data) = exif::Reader::new().read_raw(raw.to_vec()) else { return out };
    for (tag, label) in [
        (Tag::Make, "Hãng máy"),
        (Tag::Model, "Máy ảnh"),
        (Tag::LensModel, "Ống kính"),
        (Tag::PhotographicSensitivity, "ISO"),
        (Tag::ExposureTime, "Tốc độ"),
        (Tag::FNumber, "Khẩu độ"),
        (Tag::FocalLength, "Tiêu cự"),
        (Tag::DateTimeOriginal, "Thời điểm chụp"),
    ] {
        if let Some(f) = data.get_field(tag, In::PRIMARY) {
            let v = f.display_value().with_unit(&data).to_string();
            let v = v.trim_matches('"').trim().to_string();
            if !v.is_empty() {
                out.insert(label.to_string(), v);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn checker(w: usize, h: usize) -> Raster {
        let mut data = Vec::with_capacity(w * h * 3);
        for y in 0..h {
            for x in 0..w {
                let v = if (x / 4 + y / 4) % 2 == 0 { 220u8 } else { 40u8 };
                data.extend_from_slice(&[v, (x * 255 / w) as u8, (y * 255 / h) as u8]);
            }
        }
        Raster { w, h, px: Pixels::U8 { data, ch: 3 } }
    }

    #[test]
    fn region_matches_whole() {
        let r = checker(33, 21);
        let (whole, _) = r.region(0, 21);
        let (part, _) = r.region(5, 12);
        assert_eq!(&whole.c[1][5 * 33..12 * 33], &part.c[1][..]);
    }

    #[test]
    fn downscale_averages_in_linear_light() {
        // A 50/50 black-white checker averages to linear 0.5, which is sRGB 188, not 128.
        let (w, h) = (64usize, 64usize);
        let data: Vec<u8> =
            (0..w * h).flat_map(|i| if (i % w + i / w) % 2 == 0 { [255u8; 3] } else { [0u8; 3] }).collect();
        let r = Raster { w, h, px: Pixels::U8 { data, ch: 3 } };
        let small = r.resized(8, 8).expect("resize");
        let (p, _) = small.region(0, 8);
        assert!(p.c[0].iter().all(|v| (v - 0.5).abs() < 0.02), "{:?}", &p.c[0][..4]);
    }

    #[test]
    fn resize_handles_odd_sizes_and_upscale() {
        let r = checker(37, 23);
        for (tw, th) in [(1usize, 1usize), (10, 7), (74, 46), (37, 23)] {
            let out = r.resized(tw, th).expect("resize");
            let (p, _) = out.region(0, th);
            assert_eq!(p.len(), tw * th);
            assert!(p.c.iter().all(|c| c.iter().all(|v| v.is_finite() && *v >= 0.0)));
        }
    }

    #[test]
    fn orientation_tag_is_reset() {
        // Minimal little-endian TIFF: header, IFD0 with one entry (Orientation = 6).
        let mut e = vec![b'I', b'I', 42, 0, 8, 0, 0, 0, 1, 0, 0x12, 0x01, 3, 0, 1, 0, 0, 0, 6, 0, 0, 0, 0, 0, 0, 0];
        reset_exif_orientation(&mut e);
        assert_eq!(e[18], 1);
    }
}
