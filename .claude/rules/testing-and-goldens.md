---
paths:
  - "tests/**"
  - "crates/**/tests/**"
  - "crates/**/benches/**"
  - "eval/**"
---

# Testing image code

A unit test that passes says the code ran. It does not say the photo looks right. Image code
needs three kinds of evidence.

## 1. Properties (fast, no reference images)

For every operation:

- `strength = 0` returns the input exactly; default parameters on a neutral grey ramp do nothing
  surprising.
- No NaN or infinity for any in-range parameters, including on 1×1, odd sizes, fully transparent
  and out-of-range (above 1.0) inputs.
- Tiled and whole-image results match within tolerance; no seam at tile borders.
- Deterministic: same recipe and seed, same output, twice in a row and across thread counts.
- Round trips hold: decode then export keeps orientation, dimensions, ICC profile and EXIF;
  working-space conversion and back is within one 16-bit level.
- Monotonic where it should be: more exposure is never darker.

Test colour maths against published reference values, not against the code's own output.

## 2. Goldens (does it still look the same)

- `tests/golden/` holds small reference outputs for fixed recipes on a small licensed input set.
  Compare with a perceptual tolerance, not byte equality: providers and tiers differ in the last
  bits.
- State the tolerance per test and why. A tolerance loosened to make a test pass needs the same
  scrutiny as a changed golden.
- Goldens change only through `/update-goldens`, which shows each before and after for review.
  The `guard-originals` hook blocks direct writes. A golden that changed without anyone looking at
  it is a hidden regression.
- Keep fixtures small (crops, not 50 MP files) and cover the hard cases: skin in mixed light,
  hair against sky, blown highlights, deep shadows with noise, fine repeating texture, text and
  logos, an image with alpha, a 16-bit wide-gamut file, a heavily compressed JPEG.
- Fixtures must be redistributable. Record source and licence beside each one. No photos of
  private people without permission.

## 3. Looking (is it actually good)

- A change to an operation's defaults, a model, or a prompt is judged on the evaluation set with
  `/visual-qa` and the `photo-critic` agent, before and after the change, blind to which is which.
- Metrics support the judgement and never replace it. Aesthetic scorers reward saturation and
  smoothness, which is the opposite of this project's bar.
- Record the verdict and the sheets with the change, so the next person can see why it was
  accepted.

## Running tests

- Tests must pass on the lowest tier (CPU only, no network, no keys). Anything needing a GPU, a
  model download or a hosted call is opt-in and skipped by default.
- Benchmarks report the tier, provider and image size they ran on; a number without those is
  not comparable.
