#!/usr/bin/env python3
"""Objective diagnosis of one photo, plus viewable previews for Claude.

Usage:
    python inspect_image.py <image> [--out DIR] [--no-crops]

Prints one JSON object to stdout:
    file      container facts (format, size, bit depth, ICC, EXIF, alpha)
    stats     measured numbers (exposure, clipping, colour, noise, sharpness, JPEG)
    hints     plain observations derived from thresholds. They are hints, not verdicts:
              a low-key portrait is SUPPOSED to be dark. Judge them against the picture.
    previews  PNG files to open with the Read tool (overview + 100% crops)

Never modifies the input. Dev-time tool: needs numpy, Pillow, opencv-python-headless.
"""
from __future__ import annotations

import argparse
import io
import json
import sys
from pathlib import Path

import cv2
import numpy as np
from PIL import ExifTags, Image, ImageCms, ImageOps

PREVIEW_LONG_EDGE = 1568  # what Claude sees without further downsampling
CROP = 512
Image.MAX_IMAGE_PIXELS = 400_000_000


def load(path: Path):
    """Return (rgb uint8 sRGB oriented, alpha or None, facts dict)."""
    im = Image.open(path)
    facts = {
        "path": str(path),
        "format": im.format,
        "width": im.width,
        "height": im.height,
        "megapixels": round(im.width * im.height / 1e6, 2),
        "mode": im.mode,
        "bytes": path.stat().st_size,
    }
    facts["bit_depth"] = 16 if im.mode in ("I;16", "I;16B", "I;16L", "I", "F") else 8
    icc = im.info.get("icc_profile")
    facts["icc"] = None
    if icc:
        try:
            facts["icc"] = ImageCms.getProfileDescription(ImageCms.ImageCmsProfile(io.BytesIO(icc))).strip()
        except Exception:
            facts["icc"] = "present (unreadable)"
    exif = im.getexif()
    tags = {ExifTags.TAGS.get(k, k): v for k, v in exif.items()}
    try:
        sub = exif.get_ifd(ExifTags.IFD.Exif)
        tags.update({ExifTags.TAGS.get(k, k): v for k, v in sub.items()})
    except Exception:
        pass
    facts["exif"] = {
        k: str(tags[k])
        for k in ("Make", "Model", "LensModel", "ISOSpeedRatings", "ExposureTime", "FNumber",
                  "FocalLength", "DateTimeOriginal", "Software", "Orientation")
        if k in tags
    }
    facts["jpeg_quality_est"] = jpeg_quality(im)
    facts["jpeg_subsampling"] = (
        {0: "4:4:4", 1: "4:2:2", 2: "4:2:0"}.get(_subsampling(im), None) if im.format == "JPEG" else None
    )

    im = ImageOps.exif_transpose(im)
    if im.mode in ("I;16", "I;16B", "I;16L", "I"):
        a = np.asarray(im).astype(np.float32)
        im = Image.fromarray(np.clip(a / max(a.max(), 1) * 255 + 0.5, 0, 255).astype(np.uint8))
    alpha = None
    if "A" in im.getbands():
        alpha = np.asarray(im.getchannel("A"))
        facts["alpha"] = "opaque" if alpha.min() == 255 else "has transparency"
    else:
        facts["alpha"] = None
    rgb_im = im.convert("RGB")
    if icc:
        try:
            src = ImageCms.ImageCmsProfile(io.BytesIO(icc))
            rgb_im = ImageCms.profileToProfile(rgb_im, src, ImageCms.createProfile("sRGB"), outputMode="RGB")
        except Exception:
            facts["icc_convert_failed"] = True
    return np.asarray(rgb_im), alpha, facts


def _subsampling(im):
    try:
        from PIL import JpegImagePlugin
        return JpegImagePlugin.get_sampling(im)
    except Exception:
        return None


def jpeg_quality(im):
    """Estimate libjpeg quality from the luminance quantisation table."""
    q = getattr(im, "quantization", None)
    if not q or 0 not in q:
        return None
    std_mean = 57.6  # mean of the standard Q50 luminance table
    scale = float(np.mean(q[0])) / std_mean * 100.0
    quality = (200 - scale) / 2 if scale <= 100 else 5000 / scale
    return int(round(max(1, min(100, quality))))


def blocks(arr, size):
    h, w = arr.shape[:2]
    h2, w2 = h // size * size, w // size * size
    return arr[:h2, :w2].reshape(h2 // size, size, w2 // size, size).swapaxes(1, 2)


def noise_sigma(gray):
    """Immerkaer estimate per block; the low percentile approximates the noise floor in flat areas."""
    k = np.array([[1, -2, 1], [-2, 4, -2], [1, -2, 1]], np.float32)
    r = np.abs(cv2.filter2D(gray.astype(np.float32), -1, k))
    b = blocks(r, 32)
    if b.size == 0:
        return None
    sig = b.mean(axis=(2, 3)) * np.sqrt(np.pi / 2) / 6.0
    return float(np.percentile(sig, 10))


def measure(rgb):
    lab = cv2.cvtColor(rgb, cv2.COLOR_RGB2LAB).astype(np.float32)
    L = lab[..., 0] * (100.0 / 255.0)
    a, b = lab[..., 1] - 128.0, lab[..., 2] - 128.0
    chroma = np.hypot(a, b)
    gray = cv2.cvtColor(rgb, cv2.COLOR_RGB2GRAY)
    lap = cv2.Laplacian(gray, cv2.CV_32F)
    p = np.percentile(L, [1, 5, 50, 95, 99])
    mid = (L > 35) & (L < 75) & (chroma < 12)  # near-neutral midtones: where a cast shows
    stats = {
        "L_mean": round(float(L.mean()), 1),
        "L_p1_p5_p50_p95_p99": [round(float(x), 1) for x in p],
        "clip_shadows_pct": round(float((rgb.max(axis=2) <= 2).mean() * 100), 2),
        "clip_highlights_pct": round(float((rgb.min(axis=2) >= 253).mean() * 100), 2),
        "clip_any_channel_high_pct": round(float((rgb.max(axis=2) >= 254).mean() * 100), 2),
        "contrast_L_std": round(float(L.std()), 1),
        "chroma_mean": round(float(chroma.mean()), 1),
        "chroma_p95": round(float(np.percentile(chroma, 95)), 1),
        "neutral_cast_a_b": [round(float(a[mid].mean()), 1), round(float(b[mid].mean()), 1)] if mid.sum() > 500 else None,
        "global_mean_a_b": [round(float(a.mean()), 1), round(float(b.mean()), 1)],
        "noise_sigma_8bit": None if (n := noise_sigma(gray)) is None else round(n, 2),
        "sharpness_lap_var": round(float(lap.var()), 1),
    }
    return stats, L, lap


def hints(facts, s):
    out = []
    p1, _, p50, _, p99 = s["L_p1_p5_p50_p95_p99"]
    if s["clip_highlights_pct"] > 1.0:
        out.append(f"{s['clip_highlights_pct']}% of pixels are blown in all channels: highlight detail there is gone, do not try to 'recover' it by darkening (it turns grey).")
    elif s["clip_any_channel_high_pct"] > 3.0:
        out.append("One or two channels clip in the highlights: expect colour shifts in bright saturated areas (skin, sky, flowers).")
    if s["clip_shadows_pct"] > 2.0:
        out.append(f"{s['clip_shadows_pct']}% crushed blacks: lifting shadows will reveal noise and banding.")
    if p50 < 30:
        out.append("Dark overall (median L* < 30). Underexposed, or intentionally low-key?")
    if p50 > 75:
        out.append("Bright overall (median L* > 75). Overexposed, or intentionally high-key?")
    if p99 - p1 < 55:
        out.append("Narrow tonal range (flat/hazy). Contrast or dehaze may help; check it is not fog the photographer wanted.")
    c = s["neutral_cast_a_b"]
    if c and (abs(c[0]) > 4 or abs(c[1]) > 6):
        d = ("magenta" if c[0] > 0 else "green") if abs(c[0]) > 4 else ""
        e = ("yellow/warm" if c[1] > 0 else "blue/cool") if abs(c[1]) > 6 else ""
        out.append(f"Near-neutral midtones lean {' + '.join(x for x in (d, e) if x)} (a*={c[0]}, b*={c[1]}). Could be a white-balance error or the real ambience (sunset, tungsten).")
    if s["chroma_p95"] > 75:
        out.append("Already highly saturated in places: adding vibrance will clip colour and look artificial.")
    if s["chroma_mean"] < 8:
        out.append("Very low colour: monochrome or heavily desaturated. Treat as black-and-white unless told otherwise.")
    n = s["noise_sigma_8bit"]
    if n is not None and n > 4:
        out.append(f"Visible noise (sigma ~{n} on 8-bit). Denoise before sharpening or upscaling; keep some luminance grain.")
    if n is not None and n < 0.35 and facts["megapixels"] > 0.5:
        out.append("Almost no grain at all: the file may already be heavily denoised or AI-processed. Further smoothing will look waxy.")
    q = facts.get("jpeg_quality_est")
    if q and q < 75:
        out.append(f"JPEG quality ~{q}: compression blocks and ringing will be amplified by sharpening/upscaling. Deblock first.")
    if facts["megapixels"] < 1.0:
        out.append("Under 1 MP: upscaling must invent detail. Prefer a conservative model and say so.")
    if facts["bit_depth"] == 8 and facts["format"] in ("JPEG", "WEBP"):
        out.append("8-bit lossy source: large tone or colour moves will band. Keep adjustments moderate and dither on export.")
    if not facts["icc"]:
        out.append("No ICC profile embedded: assume sRGB, and embed sRGB on export.")
    elif "srgb" not in facts["icc"].lower():
        out.append(f"Wide-gamut or non-sRGB profile ({facts['icc']}): keep it through the pipeline or convert deliberately; never just drop it.")
    return out


def pick_crops(rgb, L, lap):
    """Regions worth looking at closely: finest detail, a smooth dark area (noise), a possible face."""
    h, w = L.shape
    picks = {}
    if h < CROP or w < CROP:
        return picks
    step = CROP // 2
    best_detail, best_flat = (-1, None), (1e18, None)
    for y in range(0, h - CROP + 1, step):
        for x in range(0, w - CROP + 1, step):
            v = float(lap[y:y + CROP, x:x + CROP].var())
            m = float(L[y:y + CROP, x:x + CROP].mean())
            if v > best_detail[0]:
                best_detail = (v, (x, y))
            if 12 < m < 45 and v < best_flat[0]:
                best_flat = (v, (x, y))
    if best_detail[1]:
        picks["detail"] = best_detail[1]
    if best_flat[1]:
        picks["shadow_flat"] = best_flat[1]
    try:
        casc = cv2.CascadeClassifier(cv2.data.haarcascades + "haarcascade_frontalface_default.xml")
        scale = 800 / max(h, w) if max(h, w) > 800 else 1.0
        small = cv2.resize(cv2.cvtColor(rgb, cv2.COLOR_RGB2GRAY), None, fx=scale, fy=scale, interpolation=cv2.INTER_AREA)
        faces = casc.detectMultiScale(small, 1.1, 6, minSize=(48, 48))
        if len(faces):
            fx, fy, fw, fh = max(faces, key=lambda f: f[2] * f[3]) / scale
            cx, cy = fx + fw / 2, fy + fh / 2
            picks["possible_face"] = (int(min(max(cx - CROP / 2, 0), w - CROP)), int(min(max(cy - CROP / 2, 0), h - CROP)))
            picks["_face_px"] = int(fw)
    except Exception:
        pass
    return picks


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("image", type=Path)
    ap.add_argument("--out", type=Path, default=None, help="directory for previews (default workspace/qa/<name>)")
    ap.add_argument("--no-crops", action="store_true")
    args = ap.parse_args()
    if not args.image.is_file():
        print(json.dumps({"error": f"not a file: {args.image}"}))
        return 2
    try:
        rgb, alpha, facts = load(args.image)
    except Exception as e:  # unreadable or unsupported (RAW needs the engine's decoder)
        print(json.dumps({"error": f"cannot decode {args.image.name}: {e}",
                          "note": "RAW/HEIC/EXR need the engine CLI decoder; this dev tool reads what Pillow reads."}))
        return 2

    stats, L, lap = measure(rgb)
    out_dir = args.out or Path("workspace/qa") / args.image.stem
    out_dir.mkdir(parents=True, exist_ok=True)
    previews = {}
    h, w = rgb.shape[:2]
    s = PREVIEW_LONG_EDGE / max(h, w)
    pv = cv2.resize(rgb, (round(w * s), round(h * s)), interpolation=cv2.INTER_AREA) if s < 1 else rgb
    Image.fromarray(pv).save(out_dir / "overview.png")
    previews["overview"] = str(out_dir / "overview.png")
    if not args.no_crops:
        picks = pick_crops(rgb, L, lap)
        face_px = picks.pop("_face_px", None)
        if face_px:
            stats["possible_face_width_px"] = face_px
        for name, (x, y) in picks.items():
            f = out_dir / f"crop_{name}_100pct.png"
            Image.fromarray(rgb[y:y + CROP, x:x + CROP]).save(f)
            previews[name] = str(f)

    print(json.dumps({"file": facts, "stats": stats, "hints": hints(facts, stats), "previews": previews},
                     indent=2, ensure_ascii=False))
    return 0


if __name__ == "__main__":
    sys.exit(main())
