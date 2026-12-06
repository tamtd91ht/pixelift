---
name: diagnose-image
description: Measures a photo objectively and produces viewable previews, reporting exposure, clipping, colour cast, noise, sharpness, JPEG quality, colour profile, EXIF and resolution, plus an overview and 100% crops. Use before editing any image, when asked "what is wrong with this photo", "phân tích ảnh", "ảnh này bị gì", "kiểm tra chất lượng ảnh", when an image cannot be opened with the Read tool (RAW, TIFF, very large files), or when a decision needs numbers instead of impressions.
argument-hint: "<image path>"
---

# Diagnose an image

Measure first, then look, then conclude. Numbers without looking mislead, and looking at a
downscaled overview hides exactly the things that matter (noise, focus, texture).

## Run

```
python .claude/skills/diagnose-image/scripts/inspect_image.py "<image>" [--out <dir>]
```

Run it; do not read the script. It never modifies the input. It prints JSON and writes PNGs under
`workspace/qa/<image name>/`:

- `overview.png`: the whole frame, sized for viewing
- `crop_detail_100pct.png`: the most detailed area at true 100%
- `crop_shadow_flat_100pct.png`: a smooth dark area, where noise shows
- `crop_possible_face_100pct.png`: when a face-like region was found (a hint, not a detection)

Open the overview and every crop with the Read tool.

If Python reports a missing module, the dev tools are not installed on this machine: tell the
user to run `pip install -r .claude/requirements-dev.txt` (it installs numpy, Pillow and
OpenCV). If the file is a RAW or another format the tool cannot decode, say so; decoding those
is the engine's job.

## Read the numbers

| Field | Meaning | How to use it |
|---|---|---|
| `L_p1_p5_p50_p95_p99` | lightness percentiles (0–100) | p50 is overall brightness; p99−p1 is the tonal range in use |
| `clip_highlights_pct` | all channels blown | that detail is gone; do not promise recovery |
| `clip_any_channel_high_pct` | at least one channel blown | colour shifts in bright saturated areas |
| `clip_shadows_pct` | crushed blacks | lifting will show noise and banding |
| `neutral_cast_a_b` | colour of near-neutral midtones | a\*: + magenta, − green. b\*: + yellow, − blue. Small values are normal |
| `chroma_mean`, `chroma_p95` | how colourful | high p95 means little room for more saturation |
| `noise_sigma_8bit` | noise floor in flat areas | under ~0.4 is already very clean (maybe over-processed); over ~4 is visibly noisy |
| `sharpness_lap_var` | fine-detail energy | only comparable between versions of the same picture |
| `jpeg_quality_est`, `jpeg_subsampling` | compression history | below ~75 expect blocks and ringing |
| `icc`, `bit_depth`, `exif` | container facts | decide export profile; ISO and shutter explain noise and blur |
| `possible_face_width_px` | size of the largest face-like region | small faces limit what retouching can honestly do |

## Hints are questions, not verdicts

The `hints` list comes from thresholds. A low-key portrait is supposed to be dark; a sunset is
supposed to be warm; fog is supposed to be flat. For each hint, look at the picture and decide
whether it is a flaw or the intent. When in doubt, it is the intent.

## Report

Give the user a short diagnosis in plain language:

1. What the picture is and what it seems to be going for.
2. What holds it back, most important first, each backed by a number or a crop.
3. What is fine and should be left alone.
4. What cannot be recovered from this file.

Do not start editing from this skill. Hand over to `/edit-photo` or the subject playbook.
