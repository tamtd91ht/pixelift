---
name: runtime-profile
description: Detects what the current machine can run (GPU and VRAM, RAM, CPU, loadable ONNX Runtime execution providers, configured provider keys), reports the capability tier, and chooses the appropriate model variant, provider and tile size for a task. Use when deciding which model or backend to use, when switching between the CPU-only laptop and the NVIDIA machine, when something is slow or runs out of memory, when asked "máy này chạy được gì", "có cần GPU không", "dùng GPU hay CPU", or before benchmarking.
---

# Runtime profile

Pixelift is used on more than one machine and must pick tools that fit the one it is on. The
session-start hook already printed a quick probe (look for `[pixelift runtime probe]` in
context). This skill is the deeper look and the decision procedure.

Policy and tier definitions: `.claude/rules/runtime-tiers.md`.

## Probe

```
python .claude/skills/runtime-profile/scripts/probe_runtime.py            # summary
python .claude/skills/runtime-profile/scripts/probe_runtime.py --bench    # time each loadable provider
python .claude/skills/runtime-profile/scripts/probe_runtime.py --json     # machine-readable
```

Run it; do not read the script. `--bench` needs the `onnx` Python package and reports
milliseconds per 256 px tile for every provider that loads. Once the engine exists, prefer its own
probe (`pixelift-cli runtime`), which reflects what the shipped app will actually use; this script
only mirrors it for development.

## Decide

1. **Does the task need a model at all?** Exposure, colour, curves, classical denoise, resize,
   sharpening and grain are maths and run everywhere. Most of a natural-looking edit is here.
2. **Take the tier from the probe**, then pick from what that tier allows:

   | Task | T0 cpu | T1 gpu-lite (≤ ~5 GB) | T2 and up |
   |---|---|---|---|
   | Upscale | compact model, 2×, small tiles; or classical | same on GPU, larger tiles | larger fidelity models |
   | Background removal, matting | lite matting model; portrait matting as fallback | same on GPU | full-size models |
   | Small object removal | compact inpainting model; classical for tiny spots | same on GPU | larger inpainting |
   | Subject / sky / skin masks | mobile-class segmentation | same on GPU | full-size segmentation |
   | Depth (for blur, relight) | small depth model | same on GPU | larger variants if licence allows |
   | Face restoration | only if licence-cleared; low blend | same | same |
   | Generative edit, fill, relight | **hosted only, with consent** | **hosted only, with consent** | local quantised, or hosted |

   Concrete model names, sizes and licences are in `.claude/reference/repo-landscape.md`.
3. **Pick the provider by measurement.** On Windows the practical order for both development
   machines is DirectML, then CPU. Use the GPU only if the benchmark says it is faster for this
   model at the tile size that fits in free memory. Old NVIDIA cards may not be supported by
   current CUDA builds at all; check before assuming.
4. **Size tiles from free memory**, not the card's nominal size. Start conservative, halve on an
   out-of-memory error, fall back to CPU after that.
5. **If the right tool needs more than this machine has**, do the best local option and tell the
   user what a higher tier or a hosted model would add. Do not make a hosted call without consent.

## Report

State: the tier and the hardware behind it; the provider and tile size chosen and the measurement
that justified them; anything unavailable here and the fallback used. If results will differ on
the other machine, say how.

## When the answer changes the code

Selection logic belongs in the engine's runtime module only. If this investigation shows a wrong
default (a provider that is slower, a tile size that does not fit), fix the registry entry or the
runtime policy, add a test, and record the measurement, rather than special-casing one model.
