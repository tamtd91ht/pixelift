---
paths:
  - "crates/**/runtime/**"
  - "crates/**/models/**"
  - "crates/**/inference/**"
  - "crates/**/providers/**"
  - "models/**"
  - "**/model-registry*"
---

# Runtime tiers: detect, measure, then choose

Pixelift runs on whatever machine it is started on. The two development machines are a CPU-only
laptop (integrated graphics, 16 GB RAM) and a desktop with a 3 GB NVIDIA card. No GPU is required
for the core product. Nothing about hardware is assumed at compile time or hard-coded.

## Tiers

| Tier | Detected as | Runs locally | Does not run locally |
|---|---|---|---|
| **T0 cpu** | no discrete GPU | all classical operations; small ONNX models on CPU (or iGPU when it measures faster) | diffusion of any kind |
| **T1 gpu-lite** | discrete GPU under ~5.5 GB VRAM | T0 plus the same ONNX models on GPU, small tiles, one model in memory at a time | diffusion; large transformer restorers |
| **T2 gpu-mid** | ~5.5–15 GB VRAM | T1 plus larger restorers; quantised diffusion editing | full-precision large editors |
| **T3 gpu-high** | 15 GB VRAM or more | everything with open weights | — |

Hosted models are a separate capability, not a tier: available when a provider key is configured
and the user has agreed to send that photo out. Claude as planner and critic is always on (it is
the product's brain) and also needs the network; without it the app still applies saved recipes
and manual adjustments.

Tier names and thresholds live in one place in the engine (the runtime module). The session probe
hook and `.claude/skills/runtime-profile/scripts/probe_runtime.py` mirror them: change all three
together.

## How selection works

1. **Probe once at start-up**: adapters, VRAM total and free, RAM, cores, which ONNX Runtime
   execution providers actually load, which provider keys exist. Cache the profile.
2. **Benchmark before trusting a provider.** "Available" is not "faster": an integrated GPU is
   often slower than the CPU for small models, and a 3 GB card can lose to the CPU once tiles
   shrink. On first use time a real tile per provider, keep the winner per model, and cache it
   keyed by hardware, driver and model hash.
3. **Each model declares what it needs** in the registry (minimum tier, memory per tile size,
   whether fp16 is safe). The runtime picks model variant, provider, precision and tile size from
   the profile. Operation code asks the runtime for a session and never names a provider.
4. **Degrade, do not fail.** Out of memory or a provider error means: halve the tile, then fall
   back to CPU, then to a lighter model, then to the classical method. Record the path actually
   taken in the edit's log so results are explainable.
5. **Say when the machine limits quality.** If the best tool for the job needs a higher tier, do
   the best local option and tell the user what a larger machine or a hosted model would add.
   Never silently substitute a hosted call.
6. **User override wins.** A setting can force CPU, force a provider, or forbid hosted models.

## Memory discipline

- Budget from *free* memory at run time, not the card's nominal size; leave headroom for the
  desktop and the webview.
- Tile with overlap and feathered blending; a visible seam is a bug. Tile size comes from the
  runtime, not a constant.
- One heavy model resident at a time on T0 and T1; release sessions when idle.
- Large images stream or tile. Do not hold several full-resolution f32 copies of a 50 MP photo.

## What was measured (2026-12-07, T0 laptop, i7-1185G7, Iris Xe, 16 GB)

- DirectML on the Iris Xe: building the BiRefNet session took minutes and the run hit the driver
  time limit (TDR). Local models therefore try DirectML only with a discrete GPU; a model whose GPU
  run fails is written to `gpu-failed.txt` in the models folder and goes to the CPU next time.
- ONNX Runtime's CPU arena (BFCArena) failed intermittently to allocate for BiRefNet at 1024².
  The CPU session runs with the arena and memory pattern off; no failure since.
- BiRefNet lite at its fixed 1024² input peaks at 5.3–6.0 GB of private memory during a run
  (graph optimisation level and thread count change nothing). When commit ran out the app
  aborted ("memory allocation of … bytes failed") and took the user's edit with it. Matting now
  checks available commit first and refuses with a Vietnamese message below ~6.6 GB. A smaller
  or dynamic-shape matting model is the real fix (`/add-model`).
- CPU timings: BiRefNet lite opens in about 10 s and runs in 19–40 s; MI-GAN opens in about 1 s and
  runs in about 2 s at 512². PatchMatch synthesis is capped at 9 MP of window.

## Verify, never assume

Driver, CUDA and execution-provider support for old cards changes between releases. Before
relying on a provider for a tier, check the current ONNX Runtime requirements and test on the real
machine. `.claude/reference/repo-landscape.md` records what was verified and when.
