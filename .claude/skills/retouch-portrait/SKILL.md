---
name: retouch-portrait
description: Playbook for retouching photos of people so they stay recognisably themselves, covering skin tone and texture, blemishes, eyes and teeth, hair edges, face restoration limits, background and light. Use when the image contains a person or face and the task involves skin, face, portrait, selfie, headshot, wedding, family or ID-style photos, or requests like "làm đẹp da", "chỉnh chân dung", "xoá mụn", "làm mịn da", "ảnh thẻ", "retouch", "beautify", "smooth skin", "fix my face".
---

# Portrait retouching

The person must still be that person: same face, same age, same skin, on a good day, in good
light. People spot a retouched face faster than any other artefact, and they notice most of all
when it is their own.

## Read the face first

Run `/diagnose-image` and open the face crop at 100%. Establish:

- **Face size in pixels.** Under roughly 150 px wide there is no pore-level detail to protect or
  restore; work on tone and colour only and do not promise skin work.
- **The light**: where it comes from, how hard, what colour. All edits keep that light.
- **Skin as it is**: tone, undertone, freckles, moles, scars, texture, shine. These are identity.
- **What bothers this photo**: usually colour cast on skin, underexposed face, harsh shine,
  temporary blemishes, noise, not "imperfect skin".

## Order of work

1. **White balance for the skin.** Most "bad skin" is a colour cast. Correct until skin looks
   like skin under that light; keep intentional warmth (golden hour, tungsten interiors).
2. **Exposure on the face**, with a soft subject or face mask if the background is brighter.
   Keep shadows that shape the face; do not flatten it into a passport photo unless it is one.
3. **Temporary blemishes only**: spots, scratches, stray hairs across the face, dust. Moles,
   freckles, scars, birthmarks, wrinkles and under-eye structure stay unless the user asks.
4. **Even out, do not smooth.** Reduce blotchy redness and uneven tone in the low frequencies;
   leave pores and fine hair untouched. Soften shine by lowering highlights on skin, not by
   blurring. Wrinkles may lose a little contrast; they do not disappear.
5. **Eyes and teeth, barely.** A slight lift to the iris and a small cut in yellow on teeth.
   Whites of the eyes stay off-white with their shading. Nothing in the face becomes brighter
   than the brightest skin highlight.
6. **Hair and edges.** No smoothing or denoise that fuses strands. Any background work uses a
   soft matte checked at 100% around the hair.
7. **Finish**: gentle global contrast and vibrance with skin protected; grain to restore surface.

## Limits that keep it natural

| Control | Stay within | Why |
|---|---|---|
| Skin evening | 0.15–0.35 | Beyond that pores vanish and it reads as a filter |
| Luminance denoise on skin | low; use chroma denoise instead | Luma denoise is what makes wax |
| Sharpening on skin | none, or edges only | Sharpened pores look like disease |
| Clarity / local contrast on faces | zero or negative | Ages the face and digs out texture |
| Skin hue shift | within a few units of the source after white balance | It is their skin colour |
| Skin lightness | follows the exposure correction only | Never lighten or darken skin tone as a "beauty" step |
| Face restoration blend | 0.3–0.6, high fidelity | Above that it becomes someone else |

## Models

- **Face restoration** is for degraded faces only (tiny, blurred, heavily compressed, old scans).
  On a sharp modern photo it removes real texture and substitutes a generic face. When used:
  high fidelity, partial blend through a feathered face mask, then re-grain. Check the weights'
  licence first; several popular ones are non-commercial.
- **Identity gate**: after any model touched a face, compare with the source at 100%. If
  expression, eye shape, nose, mouth or age changed, lower the blend or drop the step.
- **Background blur or replacement** needs a good hair matte and, for blur, depth. A sharp cut-out
  on a blurred background is worse than the original background.
- **Generative edits on people** (clothes, hair, pose, removing someone) are requested changes,
  never defaults. Composite under a mask, keep the face pixels original wherever possible.

## Never by default

Slimming, reshaping face or body, enlarging eyes, changing skin colour, removing permanent
features, changing apparent age or ethnicity, swapping faces. If the user explicitly asks for a
shape or feature change on their own photo, do it honestly at the strength asked and report it as
an alteration. Face swaps onto another person are not done.

## QA focus

Run `/visual-qa`, then at 100%: pores present on cheeks and forehead; freckles and moles where
they were; eyes with shading and veins; lips with texture; hairline and stray hairs intact; skin
colour consistent between face, neck and hands; no halo around the head. In the numbers:
`grain_ratio` not far below 1, `skin_tone_shift_a_b` small unless white balance was the fix.

For several photos of the same person or session, use one recipe for all and adjust only
exposure and white balance per frame, so skin looks the same across the set.
