# Edit recipe: schema, operations, safe ranges

> **What the engine runs today.** The source of truth is `pixelift-cli ops` (from
> `crates/pixelift-core/src/ops.rs`): `exposure`, `contrast`, `highlights`, `shadows`, `levels`,
> `white_balance`, `vibrance`, `saturation`, `denoise`, `sharpen`, `clarity`, `grain`. Each step is
> `{op, params, strength, enabled, why}` and the engine orders them itself. Anything else named
> in this document (crop, local masks, heal, dehaze, skin work, upscaling) is design vocabulary
> for operations still to be added with `/add-edit-operation`; a recipe using them is rejected.
> Content that must be invented goes through the assistant's generative edit, not a recipe.


A recipe is the complete, replayable description of an edit. It is what Claude plans, what the
user adjusts, what the engine renders, and what gets stored beside the result.

**Source of truth:** once the engine exists, `pixelift-cli ops --json` (the operation registry)
defines the real operation names, parameters and ranges. This file is the design contract the
engine is built to and the vocabulary to use until then. If the two disagree, the engine wins and
this file gets corrected.

## Contents

- [Schema](#schema)
- [Order of operations](#order-of-operations)
- [Operations and safe ranges](#operations-and-safe-ranges)
- [Masks](#masks)
- [Export](#export)
- [Example](#example)

## Schema

```json
{
  "version": 1,
  "source": "workspace/in/IMG_0412.jpg",
  "intent": "what the user asked for, in their words",
  "subject": "portrait | product | landscape | restoration | graphic | mixed",
  "preserve": ["warm evening light", "freckles"],
  "seed": 41207,
  "steps": [
    {
      "op": "white_balance",
      "params": { "temp": 0.08, "tint": -0.02 },
      "strength": 1.0,
      "mask": null,
      "why": "neutral midtones lean blue (b* -7): shade white balance on a sunlit face"
    }
  ],
  "export": { "format": "jpeg", "quality": 92, "long_edge": null, "profile": "keep" }
}
```

Rules: `strength` is 0–1 and 0 means untouched. `mask` is null (whole image) or a mask reference.
Every step has a `why`. Parameters are normalised and resolution-independent (radii are fractions
of the long edge), so preview and full-size export match.

## Order of operations

Earlier stages feed later ones. Changing the order changes the picture.

1. **Geometry**: orientation, lens correction, straighten, crop
2. **Clean**: deblock (JPEG), denoise, remove dust and scratches
3. **Global tone and colour**: white balance, exposure, highlights and shadows, contrast curve
4. **Local**: masked tone and colour, dodge and burn, sky, subject
5. **Colour finishing**: vibrance, hue-specific corrections, skin protection
6. **Repair and generate**: object removal, inpaint, fill, relight (composited under a mask)
7. **Detail restore**: face restoration (partial), upscale
8. **Output**: resize to final size, output sharpening for that size, grain, export

Denoise before anything amplifies noise. Upscale after edits so models see clean, graded pixels
and later steps do not operate on invented detail. Sharpen for the final size only. Grain goes
last so it sits on top of everything, including generated patches.

## Operations and safe ranges

"Typical" is where natural results usually live. "Ceiling" is where artefacts usually start; going
past it needs a reason written in `why`. Ranges are starting points for judgement, not targets.

| Op | Parameters | Typical | Ceiling / what breaks |
|---|---|---|---|
| `white_balance` | `temp`, `tint` (−1…1) | ±0.15 | Neutralising intentional light (sunset, candle) kills the mood |
| `exposure` | `ev` | ±0.7 | Over +1.5 EV reveals noise and banding in 8-bit sources |
| `highlights` | `amount` (−1…0) | −0.2…−0.5 | Below −0.7 turns clipped areas grey and flattens skin |
| `shadows` | `amount` (0…1) | 0.15…0.4 | Over 0.6 gives milky, noisy shadows and an HDR look |
| `contrast` | `amount`, `pivot` | ±0.2 | S-curves also raise saturation; compensate |
| `tone_curve` | control points | gentle | Steep segments posterise 8-bit sources |
| `dehaze` | `amount` | 0.1…0.3 | Over 0.5: dark halos, blue shift, noisy sky |
| `clarity` (local contrast) | `amount`, `radius` | 0.05…0.2 | Over 0.35: halos at horizons, gritty skin. Keep off faces |
| `vibrance` | `amount` | 0.1…0.3 | Preferred over saturation; protects already-saturated colours and skin |
| `saturation` | `amount` | ±0.1 | Over 0.2: neon foliage, orange skin, clipped channels |
| `hsl` | per-hue `hue`, `sat`, `lum` | small | Large hue shifts tear gradients (sky banding) |
| `denoise` | `luma`, `chroma`, `detail` | luma 0.2…0.5, chroma 0.5…0.8 | Luma over 0.6 gives plastic surfaces. Remove chroma noise freely, luminance noise sparingly |
| `deblock` | `amount` | by JPEG quality | Too strong smears fine texture |
| `sharpen` | `amount`, `radius`, `threshold` | small radius, luminance only | Halos; sharpening noise. Mask edges, skip smooth skin and sky |
| `grain` | `amount`, `size`, `roughness` | match source noise | Uniform grain over a clean generated patch still looks pasted; match locally |
| `skin_even` | `amount` | 0.15…0.35 | Works on low frequencies only; pores must survive. Over 0.5 is airbrushing |
| `heal` | points or mask | blemishes, dust | Permanent features (moles, scars, freckles) stay unless asked |
| `remove_object` | mask | small areas: classical or LaMa-class | Large or structured areas need a generative model and consent |
| `inpaint_generate` | mask, prompt, model | — | Hosted or high tier only. Composite under the mask, match colour, blur, grain |
| `relight` | direction, amount | subtle | Changes the light that was there: only on request |
| `background` | `remove` / `replace` / `blur` | — | Hair and glass edges; missing contact shadow; depth-unaware blur |
| `face_restore` | `fidelity`, `blend` | fidelity high, blend 0.3…0.6 | Only on degraded faces. Changes identity at high blend |
| `upscale` | `factor`, `model` | 2× | 4× invents most of the detail. Never upscale twice |
| `crop`, `straighten`, `perspective` | geometry | — | Resample once: combine geometric steps into one resampling |
| `lens_correct` | distortion, vignette, CA | profile-based | Removing vignette can flatten a portrait that used it |

## Masks

A mask is a soft, full-resolution alpha. References take one of these forms:

- `{"type": "subject"}`, `{"type": "sky"}`, `{"type": "skin"}`, `{"type": "background"}`:
  produced by a segmentation or matting model the runtime selects for this tier
- `{"type": "luminance", "range": [0.0, 0.25], "feather": 0.1}`: tonal range
- `{"type": "gradient" | "radial", ...}`: geometric
- `{"type": "brush", "ref": "<file>"}`: painted by the user
- Combined with `intersect`, `subtract`, `invert`, and always a `feather`

Hard-edged masks create cut-out halos. Feather relative to the subject's edge softness, check
hair and semi-transparent edges at 100%, and dilate removal masks to include the object's shadow
and reflection.

## Export

| Field | Notes |
|---|---|
| `format` | `jpeg`, `png`, `webp`, `avif`, `tiff` |
| `quality` | JPEG 90–95 for photographs with 4:4:4 or 4:2:2; lower only for a stated size budget |
| `long_edge` | null keeps size. Resize in linear light, then sharpen for the new size |
| `profile` | `keep` (default), `srgb` (web, marketplaces, anywhere unmanaged), `display-p3` |
| `metadata` | keep EXIF and copyright; strip GPS when the target is public; add AI-edit provenance when pixels were generated |
| `bit_depth` | 8 with dither for delivery; 16 for anything that will be edited again |

## Example

Backlit portrait, face about a stop under, cool white balance, noisy shadows:

```json
{
  "version": 1,
  "source": "workspace/in/anna_window.jpg",
  "intent": "make it brighter and warmer but keep it natural",
  "subject": "portrait",
  "preserve": ["window backlight rim on hair", "freckles", "soft contrast"],
  "seed": 90321,
  "steps": [
    { "op": "denoise", "params": { "luma": 0.25, "chroma": 0.7, "detail": 0.6 }, "strength": 1.0, "mask": null,
      "why": "chroma speckle in shadow side of face; lift that follows would amplify it" },
    { "op": "white_balance", "params": { "temp": 0.09, "tint": 0.01 }, "strength": 1.0, "mask": null,
      "why": "neutral midtones b* -6: window shade read as blue" },
    { "op": "exposure", "params": { "ev": 0.6 }, "strength": 1.0,
      "mask": { "type": "subject", "feather": 0.02 },
      "why": "face is ~1 stop under the window; lift subject only so the window does not blow" },
    { "op": "highlights", "params": { "amount": -0.3 }, "strength": 1.0, "mask": null,
      "why": "hold detail in the curtain" },
    { "op": "skin_even", "params": { "amount": 0.2 }, "strength": 1.0, "mask": { "type": "skin", "feather": 0.01 },
      "why": "blotchy redness on cheek; low-frequency only, freckles stay" },
    { "op": "vibrance", "params": { "amount": 0.12 }, "strength": 1.0, "mask": null,
      "why": "colour looked dull after exposure lift" },
    { "op": "grain", "params": { "amount": 0.3, "size": 0.5, "roughness": 0.5 }, "strength": 1.0, "mask": null,
      "why": "restore texture removed by denoise so skin does not read as smooth" }
  ],
  "export": { "format": "jpeg", "quality": 92, "long_edge": null, "profile": "keep" }
}
```
