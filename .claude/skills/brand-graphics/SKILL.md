---
name: brand-graphics
description: Playbook for graphic assets rather than photographs, such as logos, banners, covers, thumbnails, avatars and profile pictures, icons, and any image containing text. Covers exact shapes and brand colours, crisp edges and transparency, vectorising and enlarging logos, real text rendering, platform sizes and safe areas, and legibility at small sizes. Use for requests like "làm banner", "ảnh bìa", "thumbnail", "logo", "tách nền logo", "làm nét logo", "avatar", "ảnh đại diện", "icon", "upscale logo", "social media cover", "profile picture".
---

# Banners, logos, avatars

Different bar from photographs. A graphic is right when shapes are exact, colours are the brand's
colours, edges are crisp, and it reads instantly at the size it will be shown. Grain, film looks
and photographic denoising do not belong on flat graphics.

Photographs placed inside a banner or used as an avatar still follow the photo playbooks
(`retouch-portrait`, `product-photo`, `enhance-landscape`) for the photo itself.

## Logos

A logo is a specification, not a picture.

- **Never run a generative or GAN model over a logo.** It changes letterforms, spacing and
  proportions in ways that look fine and are wrong.
- **Enlarging**: get the vector original if one exists (ask). Otherwise vectorise the raster
  (trace to SVG), check the trace against the source at high zoom, fix corners and curves, and
  render at any size from the vector. Classical resampling is the fallback; diffusion is not.
- **Colours**: sample the flat areas and report exact values; if the user gives brand values, set
  them exactly. Do not let colour management shift them: work and export in sRGB.
- **Transparency**: remove the background to a clean alpha with anti-aliased edges. Check on
  both a dark and a light backdrop for fringes of the old background. Resize with premultiplied
  alpha, or edges go dark.
- **Deliver**: SVG when possible, plus PNG at the sizes needed, with consistent clear space.
  Never JPEG for a logo (no alpha, ringing around edges).
- Do not redesign. "Clean up" means same shapes, sharper and correct.

## Banners, covers, thumbnails

1. **Start from the destination**: exact pixel size, aspect ratio, and the safe area (profile
   pictures, buttons and device crops cover parts of covers and headers). Platform specifications
   change: look up the current one for the named platform, state it, and design to it.
2. **Text is rendered as text** by the engine with a real font, never produced by an image
   model. This keeps it sharp, correctly spelled (including Vietnamese diacritics, so check the
   font covers them), and editable.
3. **Hierarchy**: one focal element, one message. The eye should land in the same place whether
   the banner is seen full-size or as a small preview.
4. **Legibility**: strong contrast between text and what is behind it (aim for at least the
   standard accessibility contrast ratio for normal text); when text sits on a photo, darken or
   blur that area locally rather than outlining the text.
5. **Background photo**: edit it by the photo rules first. Extending a photo to fit a wide
   format (outpainting) is a generative step: consent on lower tiers, and check the seam.
6. **Margins and alignment**: consistent padding, elements on a grid, nothing touching the edge
   or the safe-area boundary.
7. **Export**: sRGB; PNG or WebP for flat colour and text, JPEG at high quality for
   photographic banners; meet the platform's file-size limit without visible compression around
   text.

## Avatars and profile pictures

- Most platforms show a **circle**: compose inside a centred circle and keep important content
  out of the corners. Deliver a square.
- The face fills most of the circle, eyes in the upper third, a little space above the head.
- **Test small**: downscale to about 48 px and 32 px and look. If the person or mark is not
  recognisable, simplify the background or crop tighter.
- Simple, uncluttered background with separation from hair and shoulders.
- Retouching follows `retouch-portrait`: it must still look like the person people will meet.
- Stylised avatars (illustrated, 3D, cartoon) are generative and only on request; the person
  must stay recognisable, and it is delivered as a stylisation.
- Logo avatars: the mark centred with clear space, on a solid brand colour, tested in the circle.

## Icons

Design on a pixel grid at the target sizes; do not shrink one large image for all sizes. Align
edges to whole pixels, test on light and dark backgrounds, export every required size.

## QA focus

`/visual-qa` helps for the photographic parts. For the graphic itself, check by looking:

- shapes and letterforms identical to the source when overlaid (logos)
- colours measure as the specified values
- edges crisp at 100%, no ringing, no fringe on light or dark backdrops
- every word spelled correctly, with correct diacritics, fully inside the safe area
- recognisable at the smallest size it will be displayed
- file format, dimensions and size match the destination's current specification
