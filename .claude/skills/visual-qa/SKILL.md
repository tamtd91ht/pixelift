---
name: visual-qa
description: Verifies an image edit by comparing before and after, with measured deltas (tone, colour, clipping, grain, detail, halos, structure, change outside the mask) and side-by-side sheets at fit and 100% to look at. Use after every edit or pipeline change that produces an image, before calling any image result done, when asked "so sánh trước sau", "kiểm tra kết quả", "ảnh có bị giả không", "does this look natural/AI/over-processed", and when judging a new model, operation default or prompt against the current one.
argument-hint: "<before> <after> [--mask <mask>]"
---

# Visual QA: before and after

An image result is not done until it has been looked at next to its source. This skill makes
that cheap and consistent.

## Run

```
python .claude/skills/visual-qa/scripts/compare.py "<before>" "<after>" [--mask "<mask>"] [--out <dir>] [--label <name>]
```

Run it; do not read the script. It never modifies its inputs. Pass `--mask` (white = the area
that was meant to change) for any local edit so leakage outside it is measured. It prints JSON and
writes sheets under `workspace/qa/<after name>/`. **Left is always before, right is always after.**

- `sheet_overview.png`: both whole frames
- `sheet_100pct_most_changed.png`, `..._finest_detail.png`, `..._least_similar.png`,
  `..._possible_face.png`: true 100% crops of the places most likely to show a problem

Open the overview and every 100% sheet with the Read tool. To inspect another spot, crop both
files at the same coordinates into the scratchpad and view those.

## Look in this order

1. **Overview, one second.** First impression: better, same, or "processed"? Is the light still
   the same light? Does anything pull the eye that did not before?
2. **Each flag the tool printed.** Go to where it points and confirm or dismiss it by looking.
3. **The standard places**, at 100%, whether flagged or not:
   - skin: pores and fine hair still there? colour still that person's colour?
   - edges of the subject, hair against the background: halo, fringe, cut-out look?
   - sky and smooth gradients: banding, blotches, noise pattern?
   - shadows: milky, noisy, blocked?
   - brightest areas: grey instead of white? clipped colour?
   - text, logos, patterns, hands, jewellery, eyes: same shapes as before?
   - the boundary of any local or generated edit: seam, different sharpness, different grain?
4. **The intent.** Did the edit do what was asked, and only that?

The full catalogue of artefacts with causes and fixes is in
[references/artifact-atlas.md](references/artifact-atlas.md). Read it when something looks wrong
and you need the cause, or when reviewing a kind of edit for the first time.

## Reading the numbers

| Field | Healthy for an enhancement | Worry when |
|---|---|---|
| `grain_ratio` | 0.6–1.3 | under ~0.45 (texture loss), over ~2 (noise amplified) |
| `fine_detail_ratio` | 0.8–1.8 | over ~2.5 (oversharpened), under ~0.5 (softened) |
| `halo_edge_overshoot` | under 0.03 | over ~0.06 |
| `chroma_ratio` | 0.95–1.2 | over ~1.3 |
| `contrast_ratio` | 0.9–1.25 | over ~1.35 |
| `clip_*_before_after` | unchanged or lower | any growth in clipped area |
| `skin_tone_shift_a_b` | within ±2 | beyond ±3 / ±4 without a white-balance reason |
| `ssim` | above ~0.8 for adjustments | under ~0.55 means content was redrawn |
| `outside_mask.changed_pixels_pct` | ~0 | anything over ~0.5 |

After an upscale, grain and detail ratios are not comparable (the tool says so): judge by eye.
No flags does not mean pass; the tool cannot see a wrong hand or a dead expression.

## Verdict

State one of:

- **Pass**: with one line on why it reads as a natural photograph.
- **Adjust**: name the artefact, where it is, and the change (which step, weaker by how much).
- **Reject**: the approach is wrong for this image; say what to do instead.

Include the sheet paths so the user can look too. When the result will become a default, a
golden, or a delivered file, also ask the `photo-critic` agent, giving it only the sheets and the
user's intent.
