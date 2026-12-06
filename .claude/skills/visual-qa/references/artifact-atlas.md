# Artefact atlas

What goes wrong, how to recognise it, what causes it, how to fix it. Grouped by where you see it.

## Contents

- [Surface and texture](#surface-and-texture)
- [Edges](#edges)
- [Tone](#tone)
- [Colour](#colour)
- [Faces and people](#faces-and-people)
- [Local edits and composites](#local-edits-and-composites)
- [Generated content](#generated-content)
- [Upscaling](#upscaling)
- [Technical and export](#technical-and-export)

## Surface and texture

| Looks like | Cause | Fix |
|---|---|---|
| Waxy, airbrushed, plastic skin or foliage | Luminance denoise too strong; GAN upscaler; face restorer at high blend; diffusion pass | Lower luma denoise, keep chroma denoise; blend restorer at 0.3–0.6; restore the source's high frequencies; add matched grain |
| Same texture everywhere, "painted" look | GAN upscaler on real photo; over-smoothing then sharpening | Fidelity-oriented model, lower factor, blend with a classical resize |
| Gritty, sandy surfaces | Sharpening noise; clarity on skin; grain too coarse | Denoise first; mask sharpening to edges; reduce clarity; finer grain |
| Worms, mazes, repeating micro-patterns | Model hallucination on noise or JPEG blocks | Deblock and denoise before the model; lower strength |
| Clean patch in a grainy photo | Generated or healed area has no grain | Estimate source grain and add it to the patch |
| Blotchy colour in shadows | Chroma noise lifted by exposure or shadows | Chroma denoise before lifting |

## Edges

| Looks like | Cause | Fix |
|---|---|---|
| Bright or dark outline along contrast edges | Unsharp mask radius or amount too high; clarity; dehaze; tone mapping | Smaller radius, lower amount, edge-aware method; reduce local contrast |
| Glow around the horizon or buildings against sky | Large-radius local contrast; graduated or sky mask misaligned | Reduce; refine the sky mask; feather to the edge softness |
| Jagged or stair-stepped edges | Nearest-neighbour or poor resize; binary mask | Proper filter; soft mask |
| Dark fringe around a cut-out | Blending or resizing non-premultiplied alpha; background colour spill | Premultiply; decontaminate edge colour |
| Light fringe around hair | Mask too wide on a bright old background | Tighter matte, colour decontamination |
| Colour fringes (purple, green) | Lateral chromatic aberration, emphasised by sharpening | Correct CA before sharpening |

## Tone

| Looks like | Cause | Fix |
|---|---|---|
| Grey, flat highlights | Recovering clipped areas; highlights pulled too far | Leave clipped areas white; roll off smoothly |
| Milky, foggy shadows | Shadows or blacks lifted too far | Lower the lift; restore a true black point |
| Crunchy "HDR" look | Clarity, structure, dehaze, strong tone mapping together | Cut local contrast; restore global contrast instead |
| Flat, lifeless | Contrast removed chasing detail everywhere | Let shadows be shadows; restore the brightness order of the scene |
| Banding in sky or gradients | Big tone or colour moves on 8-bit data; no dither | Work in float, export with dither; reduce the move |
| Subject brighter than the light allows | Subject lifted without regard to light direction | Lower; add shaping instead of flat lift |

## Colour

| Looks like | Cause | Fix |
|---|---|---|
| Neon greens, cyan sky, radioactive flowers | Saturation instead of vibrance; channel clipping | Vibrance; per-hue reduction; check clipping per channel |
| Orange or sunburnt skin | Global saturation or warm white balance | Protect skin hue; lower saturation in the orange range |
| Grey, lifeless skin | Over-neutral white balance; desaturation in skin range | Restore warmth; skin has colour |
| Colour cast after a generative step | Colour drift in the model's encode and decode | Colour-match the patch to the surrounding original |
| Colours differ between app and exported file | Profile dropped or relabelled instead of converted | Convert and embed the profile on export |
| Posterised colour transitions | Strong HSL hue shifts; 8-bit processing | Smaller shifts; float pipeline |

## Faces and people

| Looks like | Cause | Fix |
|---|---|---|
| A slightly different person | Face restorer or generative edit at high strength | Lower blend; raise fidelity; restrict to degraded faces |
| Eyes too bright, white or sharp | Eye enhancement overdone | Whites stay off-white; keep veins and shadow under the lid |
| Teeth like paper | Whitening by lightness | Reduce yellow saturation modestly instead |
| Missing moles, freckles, scars | Blemish removal on permanent features | Restore them; remove only temporary blemishes |
| Smoothed forehead, sharp eyelashes | Smoothing mask excludes only eyes and mouth | Use frequency-aware evening, lower amount |
| Changed face or body shape | Geometry tools or generative model | Never without an explicit request |
| Hair turned into a helmet | Hard matte; denoise on hair | Soft matte; exclude hair from smoothing |

## Local edits and composites

| Looks like | Cause | Fix |
|---|---|---|
| Visible seam or rectangle | Patch pasted without feather; tile borders | Feathered blend in linear light; overlapping tiles |
| Patch sharper or softer than surroundings | Model output at a different resolution or depth of field | Match blur to the local focus |
| Everything shifted slightly | Whole generated frame used instead of the masked region | Composite only the masked region over the original |
| Subject floats | No contact shadow; wrong shadow direction | Add a soft contact shadow consistent with the light |
| Subject lit from the wrong side for the new background | Background replaced without relighting | Choose a background that matches, or relight subtly |
| Ghost of the removed object | Mask did not include shadow or reflection | Dilate the mask to cover them |
| Fake blur with sharp halos around subject | Depth-unaware blur; bad matte | Depth-based blur with a refined matte, or less blur |

## Generated content

| Looks like | Cause | Fix |
|---|---|---|
| Garbled text, wrong logo, altered pattern | Generative model redrew it | Never generate over text or logos; composite the original pixels back |
| Extra, fused or missing fingers; odd jewellery | Generative model on hands and small structure | Mask them out of the edit; restore from the source |
| Repeated objects, cloned texture | Fill model copying context | New seed; smaller mask; different method |
| Implausible structure (lines that do not continue) | Large hole with a non-generative remover | Use a generative fill with consent, or crop |
| Too clean, too symmetrical, too perfect | Model's prior replacing the photograph | Lower strength; keep more of the original |

## Upscaling

| Looks like | Cause | Fix |
|---|---|---|
| Invented detail that was not there (faces in crowds, lettering) | Factor too high; generative upscaler | 2× at most for real photos; fidelity model |
| Sharp but plastic | GAN upscaler | Blend with classical resize; add grain after upscaling |
| Enlarged JPEG blocks and ringing | Upscaling compression artefacts | Deblock first |
| Seams in a grid | Tiling without overlap | Overlap and feather tiles |
| Softer than expected | Upscaled twice or resized after | Run once at the model's native factor, then one resample |

## Technical and export

| Looks like | Cause | Fix |
|---|---|---|
| Rotated or mirrored result | EXIF orientation ignored or applied twice | Apply once at decode, write orientation 1 |
| Missing transparency, black background | Alpha dropped by an 8-bit RGB conversion or JPEG export | Keep RGBA; export a format with alpha |
| Half-level darkening, slight banding | Float to integer by truncation | Round; dither |
| Missing camera data or copyright | Metadata not carried to export | Copy EXIF and XMP; strip only what the target requires |
| Slight overall softness with no reason | Extra resample (rotate, then crop, then resize) | Combine geometry into one resampling |
