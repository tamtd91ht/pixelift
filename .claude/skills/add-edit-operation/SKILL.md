---
name: add-edit-operation
description: Workflow for adding or changing an image operation in the Rust engine (for example exposure, denoise, vibrance, grain, sharpen, a mask type, or a model-backed step) so that it is correct in linear light, deterministic, tile-safe, strength- and mask-aware, published in the operation schema that Claude and the UI consume, and covered by property tests and goldens. Use when implementing a new edit, filter, adjustment or op, when a recipe needs an operation the engine lacks, or when changing an existing operation's maths or defaults.
argument-hint: "<operation name> [what it should do]"
---

# Add or change an edit operation

The most repeated development task in this project. An operation is done when it is correct,
published in the schema, tested, and has been looked at on real photos.

Operation: $ARGUMENTS

Rules that apply throughout: `.claude/rules/image-pipeline.md` (engine), and
`.claude/rules/testing-and-goldens.md` (tests). Read both if they are not in context.

## 1. Define it before coding

Write down, in the operation's doc comment:

- **What it does to a picture**, in one sentence a photographer would recognise.
- **Parameters**: name, unit, range, default, and what the ends of the range look like. Normalise
  to resolution-independent values (radii as a fraction of the long edge).
- **Where the maths runs**: linear light for anything physical (blur, blend, resize, noise);
  a perceptual space for decisions about saturation, hue and tone. Say which and why.
- **Scope**: per-pixel, local neighbourhood (state the radius, for tile overlap), or global
  (needs whole-image statistics, so it computes them once and then applies per tile).
- **What it must not do**: the artefacts this kind of operation is known for. Look them up in
  `.claude/skills/visual-qa/references/artifact-atlas.md` and design against them.
- **Safe range** for natural results, to go into the recipe reference.

Check an established reference for the algorithm (a paper, or how darktable or RawTherapee
approach it, for the idea, not the code: both are GPL). Do not derive colour science from memory.

## 2. Find the pattern

Read two existing operations of the same scope and their tests before writing anything, and
follow their structure, naming and registration. If this is the first operation, propose the
operation trait and registry to the user first: every later operation inherits that shape.

## 3. Implement

- Pure function of (image, parameters, mask, seed). `strength = 0` returns the input exactly;
  blend the result with the input by strength and by the mask, in linear light.
- Parameters are a typed struct with ranges declared as data, validated and clamped on entry.
- No `unwrap`, `expect` or panics; no unseeded randomness; no hard-coded device or tile size
  (model-backed operations ask the runtime for a session; see `.claude/rules/runtime-tiers.md`).
- Handle alpha (premultiplied), values above 1.0, 1×1 images, and very large images.
- Model-backed operation: the model goes through `/add-model` first. Input and output
  conversion (colour encoding, range, channel order, layout) lives next to the model definition.
  Provide the classical fallback in the same operation.

Fix whatever the `lint-image-code` hook reports after each edit, or mark a deliberate exception
with a reason.

## 4. Publish it

- Register it in the operation registry so it appears in the schema (name, parameters, ranges,
  defaults, scope, version). Claude plans against that schema and the UI builds controls from it;
  nothing is written twice by hand.
- Changing the maths or a default of an existing operation: bump the operation's version and
  keep the old behaviour renderable, so existing recipes still produce the same picture.
- Add or update its row in `.claude/skills/edit-photo/references/recipe.md` with the typical
  range and what breaks beyond it.

## 5. Test

Property tests (fast, no reference files):

- identity at `strength = 0`; no change on a neutral ramp at defaults where that applies
- no NaN or infinity across the parameter range, on tiny, odd-sized, transparent and
  out-of-range inputs
- tiled equals whole-image within tolerance; deterministic for a fixed seed
- monotonic where it should be; colour maths checked against published reference values

Then a golden test on two or three fixtures that stress it (see the fixture list in the testing
rule). New goldens are created through `/update-goldens`.

Run the crate's tests and `cargo clippy` for the workspace. Report the actual output.

## 6. Look at it

Apply the operation at default, typical-high and maximum strength to at least one photo of each
kind it will meet (a face, a landscape with sky, a product, a noisy low-light frame), and run
`/visual-qa` on each. This is where wrong defaults and halos are found; tests do not find them.
Adjust the default and the safe range from what you see. For a default that every user will get,
ask the `photo-critic` agent for a blind verdict.

For colour or tone maths, have the `color-pipeline-reviewer` agent review the diff.

## 7. Report

What the operation does, its parameters and chosen defaults with the reason, test results, the
QA sheets, and any known limit (for example "halos above 0.4 on hard horizon edges").
