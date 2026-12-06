---
name: product-photo
description: Playbook for product and e-commerce images where the product must stay exactly true, covering colour accuracy, clean cut-outs, white or lifestyle backgrounds, contact shadows and reflections, dust clean-up, and consistent sets for a catalogue or marketplace. Use for product shots, catalogue or shop listings, packshots, food and item photos for sale, and requests like "ảnh sản phẩm", "tách nền", "nền trắng", "ghép nền", "đổ bóng", "ảnh bán hàng", "remove background", "white background", "product listing".
---

# Product photography

The buyer will hold the real thing next to this picture. The product's colour, shape, material,
label and proportions are facts and do not change. Everything else (background, light quality,
cleanliness, framing) is fair to improve.

## Two zones, two sets of rules

- **Product pixels**: correct, clean, sharpen. Never regenerate. No generative model runs over
  the product: it will redraw text, logos, stitching and proportions convincingly and wrongly.
- **Everything around it**: background, surface, shadow and reflection may be replaced, extended
  or generated, then matched to the product's light.

When a generative step is used anywhere in the frame, the original product pixels are composited
back on top through the matte afterwards.

## Order of work

1. **Colour truth.** Set white balance from a neutral in the frame (white card, grey surface,
   white packaging). If the user gives the real colour (a hex value, a brand reference, a second
   photo), match to it and say how close it got. Do not "improve" the product's colour.
2. **Exposure and contrast** so the material reads: texture in whites, detail in blacks, no
   clipped channel on saturated products (reds and oranges clip first).
3. **Clean up**: dust, fingerprints, scratches on the surface it stands on, sensor spots. Leave
   real features of the product (seams, grain of the material, intended texture).
4. **Cut-out** when the background changes: a soft, full-resolution matte. Check at 100% every
   difficult edge: glass and transparent parts, fur and fabric fringe, thin straps, holes,
   reflective edges that picked up the old background colour (decontaminate the spill).
5. **Background**:
   - *Pure white* for marketplaces: real white, even, with the product's own contact shadow kept
     or rebuilt. A product with no shadow on white looks like a sticker.
   - *Lifestyle or scene*: the scene's light direction, colour and softness must agree with the
     light on the product. If they cannot agree, change the scene, not the product.
6. **Shadow and reflection**: one soft contact shadow where it touches the surface, plus a
   fainter cast shadow in the direction opposite the key light. Reflections only on surfaces that
   would reflect, faint and fading.
7. **Framing**: straighten verticals, centre, consistent margin around the product, consistent
   scale across a set.
8. **Output sharpening** for the delivery size; no grain on clean studio shots unless the source
   had it.

## Sets

A catalogue is judged as a set. Build one recipe on a representative image, then apply it to all:
same white balance, background value, shadow style, margin, crop ratio and output size. Lay
several results side by side and compare background whites and product scale before delivering.

## Delivery

- sRGB, converted and embedded, unless the destination states otherwise: shops and browsers are
  frequently unmanaged.
- PNG or WebP with alpha for cut-outs; JPEG at high quality for opaque images.
- Marketplaces publish requirements (background value, minimum size, how much of the frame the
  product fills, file size). They change: check the current specification for the user's
  marketplace rather than relying on memory, and state which spec was applied.

## Models and tiers

Matting and small clean-up run locally on every tier (see `/runtime-profile`). Scene generation,
shadow synthesis by a model and relighting are generative: hosted on the lower tiers, so they
need the user's consent to upload, and only the background region is sent when possible.

## QA focus

Run `/visual-qa` passing the **background** matte as `--mask` (white = background, the area
meant to change). The "outside mask" numbers then describe the product, which must not change
beyond the stated global corrections. Then at 100%:

- label text, logo and barcode identical to the source, letter by letter
- product colour unchanged apart from the stated white-balance correction
- edge clean all the way round: no halo, no fringe of the old background, no eaten details
- shadow direction agrees with the highlights on the product
- white background measures as white and is even from corner to corner
- nothing in the scene is larger or smaller than it could be next to the product
