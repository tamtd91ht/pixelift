# The Pixelift look: vivid, real, natural

This is the quality bar for every image Pixelift produces, whether an engine default, a model
choice or a single edit. It loads in every session because every other decision serves it.

**The test:** a person who never saw the original should believe the result is a very good
photograph. A person who did see it should say "that is what it looked like, on its best day".
If the first reaction is "nice filter" or "is that AI?", the edit failed, however sharp or
colourful it is.

## What "vivid" means here

Vivid is depth, light and clean colour separation. It is not saturation, contrast or sharpness
pushed up. Most of the gain comes from fixing what holds a photo back (wrong white balance, flat
or clipped tone, noise, haze, softness from resizing), not from adding effect.

## Principles

1. **Enhance the light that was there.** Keep its direction, its colour and the order of
   brightness in the scene. A sunset stays warm, a shaded face stays in shade, night stays dark.
2. **Smallest edit that achieves the intent.** Every operation has a strength; defaults sit below
   full. When two settings look equally good, ship the weaker one.
3. **Texture is the evidence of reality.** Skin has pores, fabric has weave, film and sensors have
   grain. Never deliver a noise-free surface. After denoising, upscaling or generating pixels,
   bring the grain back to match the rest of the frame.
4. **Protect memory colours.** Skin, sky, foliage and neutral greys are judged against what
   people know. Prefer vibrance to saturation, keep skin hue where it was unless the white balance
   was wrong, and never let a channel clip to get more colour.
5. **Keep the highlight roll-off and the blacks.** Blown areas stay white (darkening them makes
   grey). Shadows may open but stay darker than midtones. No local-contrast halos.
6. **A face is a person.** Identity, age, skin tone, face and body shape do not change unless the
   user asks for exactly that. Restoration is blended in partially and checked against the source.
7. **Invent pixels only where content must be invented.** Classical maths first, a restoration
   model second, a generative model last. A generative result is a proposal: composite only the
   masked region over the original pixels, then match its colour, blur and grain to the surroundings.
8. **Order matters.** Denoise early, global tone and colour next, local work after, upscale near
   the end, output sharpening for the final size, grain last.
9. **Looking is the test.** Nothing is done until before and after have been viewed side by side,
   both whole and at 100%. Measurements point at problems; eyes decide. Use `/visual-qa`.
10. **Say what happened.** Report what was changed, what was invented, and what could not be fixed
    (missing highlight detail, motion blur, a 300 px source). Do not hide a limit behind an effect.

## Signs of an over-processed image

Waxy or airbrushed skin. Crisp halos along edges. Neon greens and cyan skies. Grey highlights.
Lifted, milky shadows. Crunchy "HDR" micro-contrast. Eyes and teeth whiter than the brightest
skin. Identical texture everywhere. A subject that looks pasted on (wrong edge, wrong light, no
contact shadow). Text, logos, hands or jewellery that changed shape.

Graphics (logos, banners, icons) follow a different bar: exact shape, exact colour, crisp edges,
no grain. See the `brand-graphics` skill.
