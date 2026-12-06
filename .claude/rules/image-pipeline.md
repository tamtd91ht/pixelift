---
paths:
  - "crates/**/*.rs"
---

# Image engine rules (Rust)

These are the mistakes that compile, pass a unit test, and quietly make every photo worse. The
`lint-image-code` hook flags the mechanical ones after each edit; mark a deliberate exception on
the line with `// pixelift-allow: <rule-id> <reason>`.

## One working space

- Inside the engine an image is **linear-light, f32, RGBA, premultiplied alpha**, in a defined
  working gamut, with its source profile and metadata carried alongside. There is one such type;
  operations take and return it.
- Decode goes through a single entry point that: applies EXIF orientation once, reads the ICC
  profile (absent means sRGB), converts to the working space, and keeps EXIF, XMP and the original
  profile for export. The `image` crate does not rotate or colour-convert for you.
- 8-bit and 16-bit integers exist only at the edges: decode and export. Export converts to the
  output profile, applies the transfer curve, **dithers** when reducing bit depth, and re-attaches
  profile and metadata. Round, do not truncate: `as u8` cuts toward zero.
- Never drop a profile silently. Wide-gamut input stays wide-gamut unless the export preset says
  to convert, and then the conversion is real, not a relabel.

## Where the maths happens

- Blur, resize, blend, composite, sharpen, noise and anything physical run in **linear light**.
  The same code on gamma-encoded values darkens edges and shifts brightness.
- Perceptual decisions (how much saturation, tone curves, skin hue limits) use a perceptual space
  such as Oklab or Lab, converting from and back to the working space.
- Resize with a proper filter (Lanczos or Catmull-Rom for photos, area for strong reduction) on
  premultiplied alpha. Nearest-neighbour only for masks that must stay binary.
- Model inputs are whatever the model was trained on (usually sRGB-encoded, 0–1 or mean/std
  normalised, RGB or BGR, NCHW). Conversion in and out lives next to the model definition and is
  tested with a known image. A wrong channel order or range gives plausible, wrong pictures.

## Every operation

- Is a pure function of (image, parameters, mask, seed). Same inputs, same pixels, on every
  machine tier, within a stated tolerance. Randomness (grain, dither) takes the seed from the
  recipe; no clocks, no unseeded generators.
- Has `strength` in 0–1 where 0 returns the input exactly, and accepts an optional soft mask.
- Declares its parameters with ranges, defaults and units as data. That declaration is the schema
  Claude plans against and the UI builds sliders from. One source, three consumers.
- Works on any size, including 1×1 and 100 MP, and on images with alpha. Is safe to tile, or
  declares that it needs global context (for example anything using image-wide statistics).
- Produces no NaN or infinity, tolerates values outside 0–1 (scene-referred highlights), and
  clamps only at export.
- Returns typed errors. No `unwrap`, `expect` or `panic!` in engine code: a truncated JPEG or an
  exotic TIFF is ordinary input.

## Non-destructive by construction

- The original file is never modified. An edit is a **recipe** (ordered operations with
  parameters, masks and seed) applied to an immutable source; the result is rendered from it.
- Recipes are versioned, serialisable and replayable. Changing an operation's behaviour means a
  new operation version, so old recipes still render the same picture.
- Each rendered result records the recipe, engine version, model hashes and the runtime path
  taken (provider, tile size, fallbacks).

## Performance without lying

- Preview may run on a downscaled proxy; export always renders from the full-resolution source.
  Scale-dependent parameters (radii, grain size) are defined relative to image size so preview
  and export match.
- Measure before optimising. Parallelise across tiles and rows; avoid extra full-frame copies.
- A faster path must match the reference path within tolerance, proven by a test.

## Crates

Check `.claude/reference/repo-landscape.md` for the crates verified for this project and the ones
to avoid. Prefer pure-Rust dependencies; a C dependency needs a reason. Verify a crate's current
version and API in its documentation before using it, not from memory.
