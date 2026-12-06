---
name: enhance-landscape
description: Playbook for landscape, travel, cityscape, architecture and nature photos, covering dynamic range, sky, haze and depth, foliage and water colour, horizon and lens corrections, and avoiding the over-processed HDR look. Use when the image is a scene rather than a person or product and the task involves sky, sunset, mountains, sea, city, buildings, travel or outdoor photos, or requests like "ảnh phong cảnh", "ảnh du lịch", "làm trời xanh hơn", "ảnh bị mờ sương", "ảnh hoàng hôn", "make the sky pop", "more dramatic", "dehaze".
---

# Landscape and travel

The subject of a landscape is light and distance. A good edit makes the viewer feel the time of
day and the depth of the scene. A bad one makes everything equally bright, equally sharp and
equally colourful, and the place stops existing.

## Read the scene first

Run `/diagnose-image`, then decide:

- **What time and weather is it?** Golden hour stays warm, blue hour stays blue, overcast stays
  soft, fog stays foggy. The white balance of a landscape is part of its content.
- **Where is the light coming from** and what does it fall on? That is the picture; protect it.
- **How much is recoverable?** Check the clipping numbers. A blown sky stays white: do not
  darken it into grey, and do not replace it unless asked.
- **Depth cues**: distant haze, softer and bluer far away. They are what makes it look deep.

## Order of work

1. **Geometry**: level the horizon (water must be level), correct lens distortion and converging
   verticals for architecture, crop. One resampling for all of it.
2. **Clean**: sensor dust spots in the sky, chroma noise in shadows. Go easy on luminance noise.
3. **Global tone**: set white and black points; bring highlights down and open shadows
   *moderately*. Shadows stay darker than midtones. Aim for a full tonal range with a clear
   brightest and darkest area, not for detail everywhere.
4. **Sky**, through a soft sky or gradient mask: a modest darkening and a little contrast.
   Check the horizon and tree lines for halos, and the gradient for banding.
5. **Haze**: a little dehaze where atmosphere hides the subject. Keep the distant haze that
   gives depth; apply through a mask rather than globally when the foreground is already clear.
6. **Colour**: vibrance over saturation. Then check the usual offenders one by one: foliage
   (goes neon and too yellow or too cyan), sky (goes cyan or purple), water, sunset oranges
   (clip to flat yellow). Pull back the hue that leads.
7. **Local shaping**: gently brighten what the light already favours and let the rest fall away.
   This is where "vivid" comes from, not from the saturation slider.
8. **Output**: resize, sharpen for the final size (edges only, never sky or water), grain if the
   source had it or the sky needs help against banding.

## Limits that keep it natural

| Control | Stay within | What breaks beyond |
|---|---|---|
| Shadows lift | 0.15–0.4 | Flat, noisy, HDR look |
| Highlights recovery | to −0.5 | Grey clouds, dull sun |
| Clarity / local contrast | 0.05–0.2 | Halos at horizons, dirty clouds |
| Dehaze | 0.1–0.3 | Dark halos, colour shift, noise in sky |
| Sky darkening | under about ⅔ stop | Sky darker than its reflection or than the land is impossible |
| Saturation | ≤ 0.1 (use vibrance) | Neon foliage, posterised sunsets |

Physical sanity checks: a reflection is never brighter than what it reflects; the sky near the
horizon is lighter than overhead; shadows on a sunny day are cool, not black; far objects have
less contrast than near ones.

## Sky replacement and added elements

Off by default. Replacing a sky, adding sun rays, birds, a moon or people changes what happened:
do it only on request, match the scene's light and reflections, and report it as generated or
composited content. On the lower machine tiers this is a hosted generative step and needs consent.

## Night, sunrise, sunset

- Night is dark. Lift only enough to read the subject; keep blacks black; remove chroma noise,
  keep some luminance grain.
- Sunsets clip the red channel first: reduce exposure or saturation in the oranges until
  gradation returns around the sun.
- City lights: keep each light's own colour; do not neutralise mixed lighting into grey.

## QA focus

Run `/visual-qa`, then at 100%: horizon and skyline edges (halos), sky gradient (banding,
blotches, noise), foliage (colour and crunchiness), darkest shadows (milky or noisy), brightest
cloud or sun area (grey, clipped colour), water (over-sharpened ripples). At fit size: does the
eye still go where the light is, and does far still look far? In the numbers: no growth in
clipping, `contrast_ratio` and `chroma_ratio` modest, `halo_edge_overshoot` low.
