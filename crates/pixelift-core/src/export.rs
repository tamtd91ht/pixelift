//! Export: render at full resolution and write a file, carrying profile and metadata.

use std::io::Cursor;
use std::path::Path;
use std::time::Instant;

use image::codecs::jpeg::JpegEncoder;
use image::codecs::png::PngEncoder;
use image::codecs::webp::WebPEncoder;
use image::{ExtendedColorType, ImageEncoder};
use serde::{Deserialize, Serialize};

use crate::error::{Error, Result};
use crate::pipeline;
use crate::recipe::Recipe;
use crate::source::{Raster, Source};

#[derive(Clone, Debug, Deserialize)]
pub struct ExportOptions {
    /// "jpeg", "png" or "webp" (lossless).
    pub format: String,
    /// JPEG quality 1..100.
    #[serde(default = "default_quality")]
    pub quality: u8,
    /// Resize so the long edge has this many pixels. `None` keeps the size.
    #[serde(default)]
    pub long_edge: Option<u32>,
    /// Carry EXIF and the colour profile into the exported file.
    #[serde(default = "yes")]
    pub keep_metadata: bool,
}

fn default_quality() -> u8 {
    92
}
fn yes() -> bool {
    true
}

#[derive(Clone, Debug, Serialize)]
pub struct ExportReport {
    pub path: String,
    pub width: usize,
    pub height: usize,
    pub bytes: u64,
    pub millis: u64,
}

/// Largest export the engine will attempt, in pixels.
const MAX_PIXELS: usize = 120_000_000;
/// Enlarging beyond this factor only magnifies blur.
const MAX_UPSCALE: f64 = 4.0;

/// Render `recipe` over `base` and write it to `path`.
///
/// `source` supplies the metadata and profile; `base` is the pixels to render from (the opened
/// file, or the result of a generative edit). `progress(done, total)` returns `false` to cancel.
pub fn export(
    source: &Source,
    base: &Raster,
    recipe: &Recipe,
    path: &Path,
    opts: &ExportOptions,
    mut progress: impl FnMut(usize, usize) -> bool,
) -> Result<ExportReport> {
    let started = Instant::now();
    if same_file(path, Path::new(&source.info.path)) {
        return Err(Error::Invalid("không ghi đè lên ảnh gốc: hãy chọn tên tệp khác".into()));
    }

    // Resize first, then render: radii and grain are relative to the final size, so the
    // exported picture matches the preview and sharpening suits the delivered resolution.
    let resized;
    let raster = match opts.long_edge.map(|v| v as usize).filter(|&v| v > 0 && v != base.long_edge()) {
        None => base,
        Some(target) => {
            let scale = target as f64 / base.long_edge() as f64;
            if scale > MAX_UPSCALE {
                return Err(Error::Invalid(format!("phóng to quá {MAX_UPSCALE} lần chỉ làm ảnh nhoè hơn")));
            }
            let (tw, th) =
                (((base.w as f64 * scale).round() as usize).max(1), ((base.h as f64 * scale).round() as usize).max(1));
            if tw * th > MAX_PIXELS {
                return Err(Error::Invalid(format!(
                    "kích thước xuất {tw}×{th} vượt giới hạn {} MP",
                    MAX_PIXELS / 1_000_000
                )));
            }
            resized = base.resized(tw, th)?;
            &resized
        }
    };
    let (w, h) = (raster.w, raster.h);

    let rgba = pipeline::render_raster(raster, recipe, &mut progress)
        .ok_or_else(|| Error::Invalid("đã huỷ xuất ảnh".into()))?;

    let format = opts.format.to_lowercase();
    let has_alpha = raster.has_alpha();
    let icc = if opts.keep_metadata { source.icc_out.clone() } else { None };
    let exif = if opts.keep_metadata { source.exif.clone() } else { None };
    let mut buf = Cursor::new(Vec::with_capacity(w * h));

    match format.as_str() {
        "jpeg" | "jpg" => {
            // JPEG has no transparency: composite over white.
            let rgb = over_white(&rgba);
            let mut enc = JpegEncoder::new_with_quality(&mut buf, opts.quality.clamp(1, 100));
            attach(&mut enc, icc, exif);
            enc.write_image(&rgb, w as u32, h as u32, ExtendedColorType::Rgb8).map_err(encode_err)?;
        }
        "png" => {
            let mut enc = PngEncoder::new(&mut buf);
            attach(&mut enc, icc, exif);
            write_rgb_or_rgba(enc, &rgba, w, h, has_alpha)?;
        }
        "webp" => {
            let mut enc = WebPEncoder::new_lossless(&mut buf);
            attach(&mut enc, icc, exif);
            write_rgb_or_rgba(enc, &rgba, w, h, has_alpha)?;
        }
        other => return Err(Error::Invalid(format!("định dạng xuất không hỗ trợ: {other}"))),
    }

    // Write beside the target and rename, so a failed export never leaves a half-written file.
    let bytes = buf.into_inner();
    let tmp =
        path.with_extension(format!("{}.pixelift-tmp", path.extension().and_then(|e| e.to_str()).unwrap_or("out")));
    std::fs::write(&tmp, &bytes)?;
    if let Err(e) = std::fs::rename(&tmp, path) {
        let _ = std::fs::remove_file(&tmp);
        return Err(e.into());
    }
    Ok(ExportReport {
        path: path.to_string_lossy().into_owned(),
        width: w,
        height: h,
        bytes: bytes.len() as u64,
        millis: started.elapsed().as_millis() as u64,
    })
}

fn attach(enc: &mut impl ImageEncoder, icc: Option<Vec<u8>>, exif: Option<Vec<u8>>) {
    // A format that cannot carry a profile or EXIF reports "unsupported"; that is not an error.
    if let Some(icc) = icc {
        let _ = enc.set_icc_profile(icc);
    }
    if let Some(exif) = exif {
        let _ = enc.set_exif_metadata(exif);
    }
}

fn write_rgb_or_rgba(enc: impl ImageEncoder, rgba: &[u8], w: usize, h: usize, has_alpha: bool) -> Result<()> {
    if has_alpha {
        enc.write_image(rgba, w as u32, h as u32, ExtendedColorType::Rgba8).map_err(encode_err)
    } else {
        let rgb: Vec<u8> = rgba.chunks_exact(4).flat_map(|p| [p[0], p[1], p[2]]).collect();
        enc.write_image(&rgb, w as u32, h as u32, ExtendedColorType::Rgb8).map_err(encode_err)
    }
}

/// RGBA8 to RGB8 composited over white, with exact integer rounding.
fn over_white(rgba: &[u8]) -> Vec<u8> {
    rgba.chunks_exact(4)
        .flat_map(|p| {
            let a = p[3] as u32;
            // pixelift-allow: truncating-cast integer division with +127 rounds to nearest
            let over = |c: u8| ((c as u32 * a + 255 * (255 - a) + 127) / 255) as u8;
            [over(p[0]), over(p[1]), over(p[2])]
        })
        .collect()
}

fn encode_err(e: image::ImageError) -> Error {
    Error::Encode(e.to_string())
}

fn same_file(a: &Path, b: &Path) -> bool {
    match (std::fs::canonicalize(a), std::fs::canonicalize(b)) {
        (Ok(a), Ok(b)) => a == b,
        // The target usually does not exist yet: compare the paths as written.
        _ => a.to_string_lossy().eq_ignore_ascii_case(&b.to_string_lossy()),
    }
}

/// Encode RGBA8 as JPEG in memory (for sending a preview to a model). Alpha is dropped over white.
pub fn encode_jpeg(rgba: &[u8], w: usize, h: usize, quality: u8) -> Result<Vec<u8>> {
    let rgb = over_white(rgba);
    let mut buf = Cursor::new(Vec::new());
    JpegEncoder::new_with_quality(&mut buf, quality.clamp(1, 100))
        .write_image(&rgb, w as u32, h as u32, ExtendedColorType::Rgb8)
        .map_err(encode_err)?;
    Ok(buf.into_inner())
}

/// Encode RGBA8 as PNG in memory.
pub fn encode_png(rgba: &[u8], w: usize, h: usize) -> Result<Vec<u8>> {
    let mut buf = Cursor::new(Vec::new());
    PngEncoder::new(&mut buf).write_image(rgba, w as u32, h as u32, ExtendedColorType::Rgba8).map_err(encode_err)?;
    Ok(buf.into_inner())
}
