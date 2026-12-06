---
name: restore-old-photo
description: Playbook for restoring old, scanned, faded or damaged photographs while keeping them authentic, covering scratches, dust, tears, stains, fading and colour shift, low resolution, small degraded faces, and optional colourisation. Use for scanned prints, family archive photos, damaged or very low-quality images, and requests like "phục chế ảnh cũ", "phục hồi ảnh", "ảnh bị xước/ố/phai màu", "tô màu ảnh đen trắng", "làm nét ảnh cũ", "restore old photo", "colorize", "repair scratches".
---

# Restoring old photographs

A restored photograph is a document of real people and a real moment. The job is to remove what
time did to the print, not to redraw what the camera recorded. Wherever the restoration has to
guess, the guess is marked and the user is told.

## Triage

Run `/diagnose-image` and look at the crops. Sort what you see:

| Kind | Examples | Approach |
|---|---|---|
| **Damage on the surface** | dust, scratches, creases, tears, stains, tape, mould, silvering | Remove: these are not part of the image |
| **Ageing of the image** | fading, yellowing, colour shift of dyes, low contrast | Reverse with tone and colour, carefully |
| **Limits of the original** | grain, soft focus, low resolution, motion blur | Mostly keep: this is how the photo was |
| **Missing content** | torn-off corners, holes, areas lost to damage | Can only be invented: needs consent, gets reported |
| **Scan problems** | skew, borders, moiré from print halftone, scanner dust, glare | Fix first |

Ask what the result is for (screen, a small print, a large print, an archive): it decides how far
to go on resolution. Ask before colourising or reconstructing missing areas.

## Order of work

1. **Scan fixes**: deskew, crop the border (keep a version with the full original border if it
   carries writing or a studio mark), remove halftone moiré before anything sharpens it.
2. **Surface damage**: small dust and thin scratches with classical or compact inpainting, under
   a mask that covers only the damage. Work at full resolution and check that fine real detail
   (eyelashes, lace, text) was not "repaired" away. Large or structured damage (a tear through a
   face) needs a generative fill, with consent, low strength, and the result marked as
   reconstruction.
3. **Tone**: set black and white points; restore midtone contrast gently. Faded prints have a
   lifted black and compressed range, but old photographs were also softer than modern ones.
4. **Colour**:
   - *Black and white*: decide neutral or keep the original toning (sepia, selenium). Yellowing
     from age is damage; deliberate toning is not. When unsure, keep a hint of warmth.
   - *Faded colour*: dyes fade unevenly, usually leaving a magenta or yellow cast. Correct per
     channel (black and white point for each), then check a known neutral and skin.
5. **Noise and grain**: remove scanner noise and colour speckle. Keep film grain; it carries the
   image. A grainless old photo looks like a modern fake.
6. **Faces**, only if degraded and only now: restoration at high fidelity and low blend (0.3–0.5)
   through a feathered mask, then compare with the source. Several people who knew the person
   will look at this; a pleasant stranger's face is a failure. Licence-check the model first.
7. **Resolution**: a conservative 2× with a fidelity-oriented model, or classical resampling.
   Scanning again at higher resolution beats any upscaler: suggest it when the source is a small
   scan of a print the user still has.
8. **Finish**: mild sharpening for the output size, grain matched to the original so repaired
   areas blend in.

## Colourisation

Only on request. Colours of clothes, eyes, walls and cars are guesses unless the user supplies
facts. Use any facts given, keep saturation restrained (period colour photographs were muted),
and deliver it as an interpretation alongside the restored monochrome version, never instead of it.

## Authenticity rules

- Do not add what was not there: no sharper eyes drawn in, no invented teeth, no modern skin.
- Do not remove what was there: period texture, vignetting from the lens, the paper's tone if the
  user wants it kept.
- Keep the original scan untouched and deliver: the restored version, the recipe, and a plain
  list of every area that was reconstructed rather than cleaned.
- Historical, legal or journalistic images get cleaning and tone only, unless told otherwise.

## Tiers

Cleaning, tone, colour correction and conservative upscaling run on every machine. Generative
reconstruction and colourisation are hosted on the lower tiers and need consent to upload. See
`/runtime-profile`.

## QA focus

Run `/visual-qa` with the damage mask when one exists (`--mask`): outside it, only tone and
colour should have moved. At 100%: faces still the same people; repaired scratches leave no
smooth trails; grain continuous across repairs; no worm-like or painted textures from a model;
text, medals, jewellery and patterns unchanged. Expect a large tone change (so `contrast_ratio`
and clipping need a look) but `ssim` should stay high outside reconstructed areas.
