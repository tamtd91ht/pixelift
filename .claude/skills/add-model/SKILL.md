---
name: add-model
description: Workflow for evaluating and integrating an AI model or hosted provider into Pixelift, covering licence clearance for the weights, format and safety checks, which machine tiers can run it, registry entry with hash and requirements, pre- and post-processing, measured speed and memory, and a blind quality comparison against the current choice. Use when adding, replacing, upgrading or comparing a model (upscaler, matting, segmentation, inpainting, face restoration, depth, denoise, generative editor) or an image API provider, or when asked "thêm model", "dùng model nào", "tích hợp model", "which model should we use for X".
argument-hint: "<model or provider> [for which task]"
---

# Add or replace a model

A model earns its place by being legal to ship, runnable on the machines we have, and visibly
better than what it replaces on our own photos. In that order.

Candidate: $ARGUMENTS

Policy: `.claude/rules/models-and-licences.md` and `.claude/rules/runtime-tiers.md`.
Known landscape: `.claude/reference/repo-landscape.md` (dated; verify anything you rely on).

## 1. Is a model needed?

State the task and what the current solution (classical or model) fails at, with an example
image. If a classical method does the job, stop here.

## 2. Research and licence gate

Use the `model-scout` agent for the research, or do it directly. Collect and record:

- source repository and weights location, exact version or commit
- **licence of the weights**, read from the licence text itself; licence of the code; licences
  of anything it depends on at run time (base model, face or recognition models, datasets where
  the licence makes that matter)
- restrictions: non-commercial, research-only, revenue caps, territory limits, required notices
- maintenance status and whether an ONNX export exists or can be made reliably

**Stop and ask the user** if the weights are anything other than clearly permissive for
commercial use. Do not download or integrate "to try it" until they decide. Report it as not
cleared, with the alternatives that are.

## 3. Safety and format

- Accept only `.onnx` or `.safetensors`. If only a pickle-based checkpoint exists, conversion
  happens offline, outside the app, and is a task to agree with the user first.
- Record the sha256 of the exact file. Download from the pinned URL into the user's model
  directory, never into the repository.
- Inspect the graph: input and output names, shapes (fixed or dynamic), opset, precision.

## 4. Fit to tiers

Using `/runtime-profile` on this machine (and noting what remains unmeasured for the other):

- memory per tile size and precision; smallest tier that can run it and at what tile size
- which providers load it and their measured time per megapixel; whether half precision is safe
  (compare outputs against full precision)
- behaviour on failure: confirm the fallback chain works (smaller tile, CPU, lighter model,
  classical method)

A model that only runs on a tier nobody on the team has cannot be a default.

## 5. Integrate

- Registry entry: id, task, version, URL, sha256, licence and date checked, minimum tier, memory
  figures, precision, tile size limits, input and output specification.
- Pre- and post-processing next to the model definition: colour encoding, value range,
  normalisation, channel order, layout, padding to the model's stride, tile overlap and blending.
  Test it with a known image against the reference implementation's output; a wrong channel
  order or range still produces plausible pictures.
- Expose it through an operation with strength, mask and a classical fallback
  (`/add-edit-operation`). Operation code never names a provider.

For a **hosted provider**: implement the provider interface; pin a dated model version where
offered; record model id, parameters, seed, crop box and cost per call; strip metadata from
uploads; upload the smallest crop that works; never call it without the consent path. Test with
a recorded response so the suite runs offline.

## 6. Prove it is better

On the evaluation set (at least a face in mixed light, hair against sky, fine texture, a noisy
shadow, text or a logo, a compressed JPEG):

1. Render with the current choice and with the candidate, same recipe otherwise.
2. `/visual-qa` on each pair against the source.
3. Give both results to the `photo-critic` agent unlabelled and in random order; ask which is
   the more natural photograph and why.
4. Record speed, memory and the verdicts.

Adopt only if it wins on naturalness without losing on identity, text or texture, at an
acceptable cost in time. Benchmark tables and star counts are not evidence for our bar.

## 7. Record

Update `.claude/reference/repo-landscape.md` (what was chosen, what was rejected and why, date
verified) and the tier table in the `runtime-profile` skill if the recommendation changed.
Report to the user: licence status, tiers supported, measured numbers, the comparison sheets,
and the recommendation.
