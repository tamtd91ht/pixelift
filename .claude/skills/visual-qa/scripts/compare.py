#!/usr/bin/env python3
"""Before/after evidence for one edit: measured deltas plus side-by-side sheets for Claude to look at.

Usage:
    python compare.py <before> <after> [--mask MASK] [--out DIR] [--label TEXT]

Prints one JSON object:
    geometry   sizes and how the pair was aligned (an upscale is compared at the AFTER size)
    delta      measured changes (tone, colour, clipping, grain, fine detail, halos, structure)
    outside_mask  how much changed where nothing should have (only with --mask; white = edited area)
    flags      threshold-based warnings. Each names the artefact it suggests and where to look.
               A flag is a reason to look closely, not a verdict; no flag is not a pass.
    sheets     PNGs to open with the Read tool: LEFT = before, RIGHT = after, always.

Never modifies its inputs. Dev-time tool: needs numpy, Pillow, opencv-python-headless.
"""
from __future__ import annotations

import argparse
import io
import json
import sys
from pathlib import Path

import cv2
import numpy as np
from PIL import Image, ImageCms, ImageDraw, ImageOps

SHEET_PANEL = 1024  # each half of the overview sheet, long edge
CROP = 448
Image.MAX_IMAGE_PIXELS = 400_000_000


def load_srgb(path: Path):
    im = ImageOps.exif_transpose(Image.open(path))
    icc = im.info.get("icc_profile")
    if im.mode in ("I;16", "I;16B", "I;16L", "I"):
        a = np.asarray(im).astype(np.float32)
        im = Image.fromarray(np.clip(a / max(a.max(), 1) * 255 + 0.5, 0, 255).astype(np.uint8))
    if "A" in im.getbands():  # judge transparent images over mid-grey
        bg = Image.new("RGB", im.size, (128, 128, 128))
        bg.paste(im.convert("RGB"), mask=im.getchannel("A"))
        im = bg
    im = im.convert("RGB")
    if icc:
        try:
            im = ImageCms.profileToProfile(im, ImageCms.ImageCmsProfile(io.BytesIO(icc)),
                                           ImageCms.createProfile("sRGB"), outputMode="RGB")
        except Exception:
            pass
    return np.asarray(im), bool(icc)


def lab_parts(rgb):
    lab = cv2.cvtColor(rgb, cv2.COLOR_RGB2LAB).astype(np.float32)
    return lab[..., 0] * (100 / 255), lab[..., 1] - 128, lab[..., 2] - 128


def noise_floor(gray):
    k = np.array([[1, -2, 1], [-2, 4, -2], [1, -2, 1]], np.float32)
    r = np.abs(cv2.filter2D(gray.astype(np.float32), -1, k))
    h, w = r.shape
    h2, w2 = h // 32 * 32, w // 32 * 32
    if h2 == 0 or w2 == 0:
        return 0.0
    b = r[:h2, :w2].reshape(h2 // 32, 32, w2 // 32, 32).mean(axis=(1, 3))
    return float(np.percentile(b, 10) * np.sqrt(np.pi / 2) / 6)


def ssim(a, b):
    a, b = a.astype(np.float32), b.astype(np.float32)
    c1, c2 = (0.01 * 255) ** 2, (0.03 * 255) ** 2
    g = lambda x: cv2.GaussianBlur(x, (11, 11), 1.5)
    ma, mb = g(a), g(b)
    va, vb, cab = g(a * a) - ma * ma, g(b * b) - mb * mb, g(a * b) - ma * mb
    m = ((2 * ma * mb + c1) * (2 * cab + c2)) / ((ma * ma + mb * mb + c1) * (va + vb + c2))
    return float(m.mean()), m


def halo_ratio(gb, ga):
    """Share of edge pixels where AFTER overshoots the local range of BEFORE: sharpening halos."""
    k = np.ones((7, 7), np.uint8)
    hi, lo = cv2.dilate(gb, k).astype(np.int16), cv2.erode(gb, k).astype(np.int16)
    edges = cv2.dilate(cv2.Canny(gb, 60, 150), np.ones((5, 5), np.uint8)) > 0
    if edges.sum() < 100:
        return 0.0
    a = ga.astype(np.int16)
    over = ((a > hi + 6) | (a < lo - 6)) & edges
    return float(over.sum() / edges.sum())


def clip_pct(rgb):
    return float((rgb.min(axis=2) >= 253).mean() * 100), float((rgb.max(axis=2) <= 2).mean() * 100)


def measure(b, a):
    Lb, ab_, bb = lab_parts(b)
    La, aa, ba = lab_parts(a)
    gb, ga = cv2.cvtColor(b, cv2.COLOR_RGB2GRAY), cv2.cvtColor(a, cv2.COLOR_RGB2GRAY)
    cb, ca = np.hypot(ab_, bb), np.hypot(aa, ba)
    hb, sb = clip_pct(b)
    ha, sa = clip_pct(a)
    nb, na = noise_floor(gb), noise_floor(ga)
    lvb, lva = float(cv2.Laplacian(gb, cv2.CV_32F).var()), float(cv2.Laplacian(ga, cv2.CV_32F).var())
    s, smap = ssim(gb, ga)
    diff = np.abs(a.astype(np.int16) - b.astype(np.int16)).max(axis=2)
    skin = (Lb > 30) & (Lb < 85) & (ab_ > 6) & (ab_ < 30) & (bb > 6) & (bb < 35)  # coarse skin-tone gate
    d = {
        "L_mean_shift": round(float(La.mean() - Lb.mean()), 2),
        "contrast_ratio": round(float(La.std() / max(Lb.std(), 1e-3)), 3),
        "chroma_ratio": round(float(ca.mean() / max(cb.mean(), 1e-3)), 3),
        "chroma_p99_before_after": [round(float(np.percentile(cb, 99)), 1), round(float(np.percentile(ca, 99)), 1)],
        "white_balance_shift_a_b": [round(float(aa.mean() - ab_.mean()), 2), round(float(ba.mean() - bb.mean()), 2)],
        "clip_highlights_pct_before_after": [round(hb, 2), round(ha, 2)],
        "clip_shadows_pct_before_after": [round(sb, 2), round(sa, 2)],
        "noise_sigma_before_after": [round(nb, 2), round(na, 2)],
        "grain_ratio": round(na / max(nb, 0.05), 3),
        "fine_detail_ratio": round(lva / max(lvb, 1e-3), 3),
        "halo_edge_overshoot": round(halo_ratio(gb, ga), 4),
        "ssim": round(s, 4),
        "changed_pixels_pct": round(float((diff > 3).mean() * 100), 2),
        "mean_abs_diff": round(float(diff.mean()), 2),
    }
    if skin.mean() > 0.02:
        d["skin_tone_shift_a_b"] = [round(float(aa[skin].mean() - ab_[skin].mean()), 2),
                                    round(float(ba[skin].mean() - bb[skin].mean()), 2)]
        d["skin_area_pct"] = round(float(skin.mean() * 100), 1)
    return d, diff, smap


def flags(d, upscaled):
    f = []
    hb, ha = d["clip_highlights_pct_before_after"]
    sb, sa = d["clip_shadows_pct_before_after"]
    if ha - hb > 0.5:
        f.append(f"BLOWN HIGHLIGHTS: clipped area grew {hb}% -> {ha}%. Look at sky, foreheads, white fabric.")
    if sa - sb > 1.0:
        f.append(f"CRUSHED SHADOWS: clipped blacks grew {sb}% -> {sa}%. Look at hair and dark clothing.")
    if d["chroma_ratio"] > 1.3 or d["chroma_p99_before_after"][1] > max(80, d["chroma_p99_before_after"][0] + 8):
        f.append(f"OVERSATURATION: mean chroma x{d['chroma_ratio']}. Look at skin, lips, foliage, sky for neon or posterised colour.")
    if d["contrast_ratio"] > 1.35:
        f.append(f"HARSH CONTRAST: x{d['contrast_ratio']}. Check for the crunchy 'HDR' look and lost midtone gradation.")
    if not upscaled and d["grain_ratio"] < 0.45 and d["noise_sigma_before_after"][0] > 0.3:
        f.append(f"TEXTURE LOSS: grain fell to x{d['grain_ratio']} of the original. Look at skin, fabric, foliage at 100% for a waxy/plastic surface.")
    if d["grain_ratio"] > 2.2:
        f.append(f"NOISE AMPLIFIED: grain x{d['grain_ratio']}. Look at shadows and sky.")
    if not upscaled and d["fine_detail_ratio"] > 2.5:
        f.append(f"OVERSHARPENING: fine-detail energy x{d['fine_detail_ratio']}. Look for crispy edges and gritty skin.")
    if d["fine_detail_ratio"] < 0.5:
        f.append(f"SOFTENING: fine-detail energy x{d['fine_detail_ratio']}. Is the result blurrier than the source?")
    if d["halo_edge_overshoot"] > 0.06:
        f.append(f"HALOS: {d['halo_edge_overshoot']:.1%} of edge pixels overshoot. Look along high-contrast edges (horizon, hair against sky).")
    wa, wb = d["white_balance_shift_a_b"]
    if abs(wa) > 3 or abs(wb) > 4:
        f.append(f"COLOUR SHIFT: overall a*{wa:+}, b*{wb:+}. Intended white-balance change, or an unwanted cast?")
    if "skin_tone_shift_a_b" in d:
        ka, kb = d["skin_tone_shift_a_b"]
        if abs(ka) > 3 or abs(kb) > 4:
            f.append(f"SKIN TONE MOVED: a*{ka:+}, b*{kb:+} in skin-coloured areas. Check skin is not orange, magenta, grey or green.")
    if d["ssim"] < 0.55 and not upscaled:
        f.append(f"STRUCTURE CHANGED: SSIM {d['ssim']}. Content was redrawn, not adjusted: check identity, text, logos, hands, geometry.")
    if d["changed_pixels_pct"] < 0.5 and not upscaled:
        f.append("NO VISIBLE CHANGE: under 0.5% of pixels differ. Did the edit apply?")
    return f


def label(img, text):
    im = Image.fromarray(img)
    d = ImageDraw.Draw(im)
    d.rectangle([0, 0, 8 + 8 * len(text), 22], fill=(0, 0, 0))
    d.text((5, 4), text, fill=(255, 255, 255))
    return np.asarray(im)


def pair(b, a, tb="BEFORE", ta="AFTER"):
    gap = np.full((b.shape[0], 6, 3), 255, np.uint8)
    return np.hstack([label(b, tb), gap, label(a, ta)])


def crop_at(img, x, y, size=CROP):
    h, w = img.shape[:2]
    x, y = int(min(max(x, 0), max(w - size, 0))), int(min(max(y, 0), max(h - size, 0)))
    return img[y:y + size, x:x + size]


def best_window(score, size=CROP):
    """Top-left of the window with the highest mean score."""
    h, w = score.shape
    if h <= size or w <= size:
        return 0, 0
    m = cv2.blur(score.astype(np.float32), (size, size))
    y, x = np.unravel_index(np.argmax(m[size // 2:h - size // 2, size // 2:w - size // 2]), (h - size, w - size))
    return int(x), int(y)


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("before", type=Path)
    ap.add_argument("after", type=Path)
    ap.add_argument("--mask", type=Path, help="white = region that was meant to change")
    ap.add_argument("--out", type=Path, default=None)
    ap.add_argument("--label", default="", help="short name used in sheet file names")
    args = ap.parse_args()
    for p in (args.before, args.after):
        if not p.is_file():
            print(json.dumps({"error": f"not a file: {p}"}))
            return 2
    try:
        b, b_icc = load_srgb(args.before)
        a, a_icc = load_srgb(args.after)
    except Exception as e:
        print(json.dumps({"error": f"cannot decode: {e}"}))
        return 2

    geo = {"before": [b.shape[1], b.shape[0]], "after": [a.shape[1], a.shape[0]],
           "icc_before": b_icc, "icc_after": a_icc}
    upscaled = False
    if b.shape[:2] != a.shape[:2]:
        rb, ra = b.shape[1] / b.shape[0], a.shape[1] / a.shape[0]
        geo["aspect_changed"] = abs(rb - ra) > 0.01
        upscaled = a.shape[0] * a.shape[1] > b.shape[0] * b.shape[1] * 1.2
        interp = cv2.INTER_LANCZOS4 if upscaled else cv2.INTER_AREA
        b = cv2.resize(b, (a.shape[1], a.shape[0]), interpolation=interp)
        geo["aligned"] = "before resampled to the after size" + (" (upscale: detail/grain ratios are not comparable)" if upscaled else "")
        if geo["aspect_changed"]:
            geo["warning"] = "aspect ratio differs (crop/outpaint?): pixel-wise numbers are unreliable, trust the sheets."
    geo["scale"] = round(a.shape[1] / geo["before"][0], 3)

    delta, diff, smap = measure(b, a)
    fl = flags(delta, upscaled)
    if b_icc and not a_icc:
        fl.append("ICC PROFILE DROPPED: the source had a colour profile and the result has none. Colours will shift in colour-managed viewers.")
    out = {"geometry": geo, "delta": delta}

    if args.mask:
        m = np.asarray(Image.open(args.mask).convert("L").resize((a.shape[1], a.shape[0]), Image.BILINEAR))
        keep = cv2.erode((m < 16).astype(np.uint8), np.ones((9, 9), np.uint8)) > 0  # safely outside, past the feather
        if keep.sum() > 0:
            o = {"changed_pixels_pct": round(float((diff[keep] > 3).mean() * 100), 3),
                 "mean_abs_diff": round(float(diff[keep].mean()), 3),
                 "max_abs_diff": int(diff[keep].max())}
            out["outside_mask"] = o
            if o["changed_pixels_pct"] > 0.5:
                fl.append(f"EDIT LEAKED: {o['changed_pixels_pct']}% of pixels outside the mask changed. A local edit must composite only the masked region over the original pixels.")
    out["flags"] = fl

    out_dir = args.out or Path("workspace/qa") / args.after.stem
    out_dir.mkdir(parents=True, exist_ok=True)
    tag = f"_{args.label}" if args.label else ""
    sheets = {}
    h, w = a.shape[:2]
    s = min(1.0, SHEET_PANEL / max(h, w))
    small = lambda x: cv2.resize(x, (round(w * s), round(h * s)), interpolation=cv2.INTER_AREA) if s < 1 else x
    f = out_dir / f"sheet_overview{tag}.png"
    Image.fromarray(pair(small(b), small(a))).save(f)
    sheets["overview"] = str(f)

    if h >= CROP and w >= CROP:
        spots = {"most_changed": best_window(diff)}
        spots["finest_detail"] = best_window(np.abs(cv2.Laplacian(cv2.cvtColor(b, cv2.COLOR_RGB2GRAY), cv2.CV_32F)))
        spots["least_similar"] = best_window(1.0 - smap)
        try:
            casc = cv2.CascadeClassifier(cv2.data.haarcascades + "haarcascade_frontalface_default.xml")
            fs = 800 / max(h, w) if max(h, w) > 800 else 1.0
            g = cv2.resize(cv2.cvtColor(b, cv2.COLOR_RGB2GRAY), None, fx=fs, fy=fs, interpolation=cv2.INTER_AREA)
            faces = casc.detectMultiScale(g, 1.1, 6, minSize=(48, 48))
            if len(faces):
                fx, fy, fw, fh = max(faces, key=lambda r: r[2] * r[3]) / fs
                spots["possible_face"] = (fx + fw / 2 - CROP / 2, fy + fh / 2 - CROP / 2)
        except Exception:
            pass
        seen = []
        for name, (x, y) in spots.items():
            x, y = int(min(max(x, 0), w - CROP)), int(min(max(y, 0), h - CROP))
            if any(abs(x - sx) < CROP // 2 and abs(y - sy) < CROP // 2 for sx, sy in seen):
                continue  # same place as an earlier crop
            seen.append((x, y))
            f = out_dir / f"sheet_100pct_{name}{tag}.png"
            Image.fromarray(pair(crop_at(b, x, y), crop_at(a, x, y))).save(f)
            sheets[name] = str(f)
    out["sheets"] = sheets
    print(json.dumps(out, indent=2, ensure_ascii=False))
    return 0


if __name__ == "__main__":
    sys.exit(main())
