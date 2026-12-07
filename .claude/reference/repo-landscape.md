# Repo and model landscape for Pixelift

**Checked: 2026-12-06.** This field moves monthly. Treat everything here as a dated starting point
and re-verify whatever a decision depends on (use the `model-scout` agent and `/add-model`).
Markers: **[V]** verified that day from a primary source (GitHub or Hugging Face API, licence text,
crates.io, official docs); **[M]** from memory or a secondary source, not re-read. Star counts are
rounded and only indicate adoption.

## Contents

- [How the user's starting list maps to this project](#how-the-users-starting-list-maps-to-this-project)
- [Decisions taken from this research](#decisions-taken-from-this-research)
- [Rust and Tauri stack](#rust-and-tauri-stack)
- [Inference runtime on the two machines](#inference-runtime-on-the-two-machines)
- [Small models that run locally](#small-models-that-run-locally)
- [Restoration and upscaling research](#restoration-and-upscaling-research)
- [Generative editing](#generative-editing)
- [Quality metrics](#quality-metrics)
- [Applications worth studying](#applications-worth-studying)
- [Claude API facts used by the director](#claude-api-facts-used-by-the-director)
- [Claude Code configuration sources](#claude-code-configuration-sources)
- [Not verified](#not-verified)

## How the user's starting list maps to this project

Source: `D:/repo-ai-nhieu-sao.xlsx` (19 general AI repositories, star counts estimated).

| Repo | Relevance to a Rust photo editor |
|---|---|
| comfyanonymous/ComfyUI (now Comfy-Org/ComfyUI, GPL-3.0) | Reference for generative workflows; possible *separate* headless service on a high tier. Not linked or bundled (GPL, custom-node supply-chain incidents) |
| AUTOMATIC1111/stable-diffusion-webui (AGPL) | Maintenance mode, no modern models. Not used |
| pytorch/pytorch, tensorflow/tensorflow, huggingface/transformers | Where models are trained and exported from. Pixelift consumes ONNX exports; none of these ship in the app |
| ollama/ollama, ggml-org/llama.cpp, vllm-project/vllm | Local LLM/VLM serving. Not needed: Claude is the director. A local VLM could be an offline critic later, on a higher tier |
| langchain, dify, open-webui, n8n, ragflow, AutoGPT, MetaGPT, browser-use | Agent and LLM-app platforms. Not relevant to the image pipeline |
| DeepSeek-V3 / R1, openai/whisper | Text and speech models. Not relevant |

## Decisions taken from this research

1. **Tauri 2 + pure-Rust engine**, ONNX Runtime for models. Closest existing architecture:
   CyberTimon/RapidRAW (Tauri, Rust, wgpu, rawler, ONNX Runtime). It is AGPL: study, do not copy.
2. **No GPU required.** The core look comes from classical maths in linear light, which runs on
   any CPU. Models are optional accelerants chosen at run time.
3. **DirectML, then CPU, on both development machines.** CUDA is not realistic on the GTX 1050
   (details below).
4. **Claude is the planner and critic**, called over HTTPS with `reqwest` (no official Rust SDK
   yet). Recipes come back as structured output validated against the engine's schema.
5. **Licence decides the model list.** Many of the best-known models are non-commercial. The
   cleared starter set is in the table below.
6. **Generative editing is hosted-only on these machines**, opt-in per photo, behind one
   provider interface, and always composited back under a mask.
7. **Local edits shipped (2026-12-07):** BiRefNet lite (fp32, MIT) for matting and MI-GAN pipeline
   v2 (MIT) for inpainting, downloaded on demand with a SHA-256 check. MI-GAN alone left a soft,
   invented-looking fill at full resolution, so it is only the low-resolution guide: PatchMatch
   copies real patches of the photo into the hole (multi-scale, guide term at the coarsest level).
   LaMa was not taken (208 MB, fixed 512² input; the guide plus PatchMatch already beats a 512²
   fill upscaled). ISNet stays on hold for its licence. Salient matting is not instance
   segmentation: a box that crosses a pole or rail takes part of it. MobileSAM is the candidate
   to fix that.

## Rust and Tauri stack

Versions from crates.io on the check date [V]; verdicts are judgement.

| Purpose | Use | Notes |
|---|---|---|
| App shell | `tauri` 2.13 (3.0 is alpha) | Bytes to the webview via `tauri::ipc::Response` or a custom protocol; `Channel` for progress. JSON for large data is slow |
| Decode / encode | `image` 0.25 | Exposes `orientation()`, `icc_profile()`, `exif_metadata()`; does **not** auto-rotate or colour-convert. 16-bit and f32 buffers exist |
| Resize | `fast_image_resize` 6 | Use for all resampling |
| ICC colour management | `moxcms` 0.9 | Pure Rust, widely used. `lcms2` (C) only as a cross-check |
| Colour maths | `palette` 0.7, or hand-written Oklab | |
| RAW | `rawler` 0.8 (dnglab, LGPL-2.1) | Best pure-Rust decoder. `libraw-rs`, `quickraw` are dead |
| Metadata | `img-parts` 0.4 (lossless ICC/EXIF/XMP chunk copy), `kamadak-exif` (read), `little_exif` (write) | |
| Formats | `jxl-oxide` (JPEG XL decode), `ravif` (AVIF encode), `image-webp`, `tiff`, `exr`, `oxipng`, `jpeg-encoder` | `mozjpeg`, `libheif-rs`, `libavif`, `libvips` are C dependencies |
| Parallelism, arrays | `rayon`, `ndarray` | |
| GPU filters (later) | `wgpu` 31 | Major release roughly quarterly: pin |
| Vector, text | `resvg`/`usvg`, `tiny-skia`, `cosmic-text`, `vtracer` 1.0 (raster to SVG for logos) | `fontdue` has no shaping |
| Provenance | `c2pa` 0.92 (c2pa-rs) | Active, pre-1.0 churn |
| Perceptual metrics | `image-compare`, `ssimulacra2` | `dssim` is AGPL or commercial [M] |
| Avoid | `photon-rs` (stale), `kolor`, `qcms`, `wonnx` (dead) | |

WebView2 colour behaviour was not verified from a primary source: treat the webview as a preview
surface and send previews already converted and tagged.

## Inference runtime on the two machines

- **`ort`** (pykeio/ort) is at 2.0.0-rc.15 wrapping ONNX Runtime 1.31: still a release candidate,
  so pin the exact version. Features include `cuda`, `tensorrt`, `directml`, `openvino`, `webgpu`
  (experimental), `download-binaries` (fetches prebuilt binaries from pyke's CDN at build time;
  for a shipped app prefer `load-dynamic` with a pinned official `onnxruntime.dll`). [V]
- Provider registration falls back to CPU **silently** unless `error_on_failure()` is used or the
  result of `register` is checked and logged. `is_available()` only means compiled in. [V]
- **GTX 1050 (Pascal, 3 GB):** `ort`'s prebuilt CUDA binaries need CUDA ≥ 13.2 and compute
  capability ≥ 7.5; Pascal is 6.1, and CUDA 13 dropped Pascal. Pascal drivers ended at the 580
  branch (security updates only). **Use DirectML.** [V]
- **DirectML:** in sustained engineering (new work moved to Windows ML) but still shipped;
  supports any DX12 GPU including Iris Xe and the GTX 1050. Needs memory pattern off and
  sequential execution. [V]
- **OpenVINO provider** on Iris Xe is possible but needs Intel's build via `load-dynamic`
  (prebuilt availability unverified). Windows ML 2.x needs Windows 11 24H2+; driving it from
  `ort` is unverified.
- Pascal has no fast FP16: run FP32 there. Iris Xe benefits from FP16. [M]
- Pure-Rust fallbacks: `rten` (CPU, no DLL, good for small models), `tract-onnx` (CPU, small
  CNNs). `candle` and `burn` have partial ONNX support.

## Small models that run locally

Sizes and licences marked [V] were read from the Hugging Face API; others are [M]. Confirm the
weights licence before integrating (`/add-model`).

| Task | Model | Size | Weights licence | Verdict |
|---|---|---|---|---|
| Upscale | realesr-general-x4v3 (SRVGG compact) | ~5 MB | BSD-3 [M] | **Starter default** for both machines |
| Upscale | Real-ESRGAN x4plus | ~65 MB | BSD-3 [M] | Slow on CPU; GAN look, use at partial strength |
| Upscale | SPAN / OpenModelDB compact models | 1–10 MB | varies, many CC BY-NC-SA | Check each |
| Background | BiRefNet_lite | 224 MB fp32, 115 MB fp16 [V] | MIT | **Starter default**; heavy at 1024² on 3 GB |
| Background | MODNet | 26 MB (6.6 MB quantised) [V] | Apache-2.0 | Portrait fallback |
| Background | U²-Net / u2netp | 176 / 4.7 MB | Apache-2.0 [M] | Older, light |
| Background | BEN2 (PramaLLC) | — | MIT | Alternative to check |
| Background | RMBG-1.4, RMBG-2.0 (BRIA) | 44–1000 MB [V] | **Non-commercial** | Do not ship |
| Background | ISNet | 44–176 MB [V] | HF repo says AGPL-3.0, original Apache-2.0: check | Hold |
| Inpaint | MI-GAN | 29.5 MB [V] | MIT | **Starter default**, fast on CPU |
| Inpaint | LaMa (ONNX) | 208 MB [V] | Apache-2.0 | Better on larger holes; fixed 512² input, crop and paste |
| Depth | Depth Anything V2 Small | 27–99 MB [V] | Apache-2.0 (Base/Large are NC) | **Starter default** |
| Segment | MobileSAM | 28 + 16.5 MB [V] | MIT / Apache-2.0 | **Starter default** |
| Segment | SAM 2.1 hiera-tiny | 134 + 21 MB [V] | Apache-2.0 | Better masks, heavier |
| Segment | EdgeSAM | ~40 MB | **Non-commercial** [M] | Do not ship |
| Denoise | SCUNet (PSNR variant) | ~70 MB | Apache-2.0 [M] | Keeps texture; slow on CPU |
| Denoise | NAFNet | 70–460 MB | MIT [M] | Over-smooths out of domain |
| Face | GFPGAN 1.4 | 340 MB [V] | Code Apache-2.0; bundled components unclear | Hold until checked |
| Face | CodeFormer | 377 MB [V] | **S-Lab non-commercial** | Do not ship |
| Face | RestoreFormer++, PMRF | — | Apache-2.0 / MIT | Commercial-friendly candidates |

## Restoration and upscaling research

For higher tiers and for ideas. Stars and SPDX licence from the GitHub API [V] unless marked.

- **Fidelity-first upscalers** (safest for real photos): XPixelGroup/HAT, zhengchen1999/DAT,
  JingyunLiang/SwinIR (Apache-2.0; stale but stable).
- **GAN baseline:** xinntao/Real-ESRGAN (38k, BSD-3, stale): painterly texture and halos are the
  main source of the "AI plastic" look.
- **Diffusion restorers:** ByteDance-Seed/SeedVR (Apache), XPixelGroup/DiffBIR (Apache),
  cswry/OSEDiff (Apache); Fanghua-Yu/SUPIR, XPixelGroup/HYPIR, zsyOAOA/InvSR are
  **non-commercial**. All invent texture and can change faces. Newer: RedMediaTech/ODTSR,
  zhengchen1999/DOVE (Apache).
- **Loaders and catalogues:** chaiNNer-org/spandrel (MIT; restrictive architectures are split
  into a separate package, a good licence-firewall pattern), OpenModelDB (per-model licences).
- **Denoise / deblur:** megvii-research/NAFNet, swz30/Restormer, cszn/SCUNet, cszn/KAIR;
  trougnouf/nind-denoise (GPL; real-photo ISO pairs, used by RapidRAW).
- **darktable 5.6 "neural restore"** documents the practice of restoring the original's
  high-frequency bands after denoising to keep grain, and preferring 2× over 4×.
- **Segmentation, matting, depth:** facebookresearch/sam2 (Apache), sam3 (custom "SAM License",
  gated weights), ZhengPeng7/BiRefNet (MIT), danielgatis/rembg (MIT wrapper, model licences
  vary), hustvl/ViTMatte (MIT), DepthAnything V2/V3 (only some weight sizes are Apache),
  prs-eth/Marigold.
- **Colour and RAW references:** darktable, RawTherapee (GPL: read for ideas only),
  colour-science/colour (BSD-3, reference values for tests), OpenColorIO, LibRaw, dnglab.
- **Learned global tone:** HuiZeng/Image-Adaptive-3DLUT, AdaInt (Apache): artifact-free by
  construction but biased to their training set.
- **Film grain:** no dominant library; implement luminance-dependent grain in the engine.

Practice drawn from these sources: denoise early and upscale last; add grain after upscaling;
tile with ~20% overlap and feathered blending; colour-match diffusion output to the source;
reconstructive models plus controlled face recovery for people rather than generative upscalers.

## Generative editing

Hosted only on T0/T1. Prices are per image at about 1 MP and change often [mostly secondary].

| Option | Access | Notes |
|---|---|---|
| BFL FLUX 3.1 Image | API, ~$0.015–0.03 | Kontext lineage, conservative with untouched regions [M on fidelity] |
| Google Nano Banana 2.1 | API, ~$0.034 at 1K | Embeds SynthID |
| Microsoft MAI-Image-2.7 / Flash | API, ~$0.01–0.035 | Top of the editing leaderboards on the check date |
| ByteDance Seedream 5.5 | API, ~$0.028 | |
| OpenAI GPT Image 2.x | API, ~$0.05–0.21 | Re-synthesises the whole frame: always composite back |
| Qwen-Image-Edit-2511 | open weights, **Apache-2.0** | Best fully permissive editor; ~12–16 GB quantised: T2+ |
| FLUX.2-klein-4B | open weights, Apache-2.0 | Fast, weaker; T2 |
| FLUX 3 Image klein | open weights, "Kommunity" licence (revenue cap) | Read the licence before use; ~8 GB |
| Qwen-Image-2.1, Fibo 2.0, FLUX.2 dev/klein-9B, Kontext-dev | open weights, **non-commercial** | Do not ship |
| MiniMax H3-Image | open weights, territory and revenue restrictions | Unusable for most teams |

- **Removal without hallucination:** advimman/lama (Apache). Sanster/IOPaint is archived.
- **Crop-and-stitch** reference: lquesada/ComfyUI-Inpaint-CropAndStitch (GPL: idea only).
- **Relighting:** lllyasviel/IC-Light (Apache, SD1.5, alters identity and albedo); LBM relighting
  is CC BY-NC. In practice relight through an instruction editor.
- **Identity adapters** (InstantID, PuLID) depend on InsightFace models that are non-commercial.
  Multi-reference editors have largely replaced them.
- **Runtimes:** huggingface/diffusers (Apache) for in-process use; ComfyUI as a separate
  service only; leejet/stable-diffusion.cpp (MIT) is embeddable C++.
- **Provenance:** contentauth/c2pa-rs; IPTC digital source type
  `compositeWithTrainedAlgorithmicMedia` for a photo with generated regions.

No model is pixel-exact outside the edited region, because all of them pass through an encoder
and decoder: derive the mask yourself and composite only that region over the original.

## Quality metrics

- chaofengc/IQA-PyTorch (pyiqa): broad, but its README states a **non-commercial** licence. Use
  for offline research only.
- richzhang/PerceptualSimilarity (LPIPS, BSD-2), dingkeyan93/DISTS (MIT), photosynthesis-team/piq
  (Apache): fidelity to the source.
- Aesthetic predictors reward saturation and smoothness: never optimise for them.
- Identity: InsightFace weights are non-commercial; AdaFace is the alternative to check.
- No mature per-image "AI-plastic" detector exists. Pixelift's QA combines change outside the
  mask, grain and fine-detail ratios, clipping, skin-tone shift, and Claude looking at 100% crops.

## Applications worth studying

| Repo | Licence | Lesson |
|---|---|---|
| CyberTimon/RapidRAW | AGPL-3.0 | Same stack as Pixelift; float pipeline, masks, ONNX models |
| GraphiteEditor/Graphite | Apache-2.0 | Rust non-destructive node graph |
| invoke-ai/InvokeAI | Apache-2.0 | Layered canvas UX for generative edits |
| Acly/krita-ai-diffusion | GPL-3.0 | Regions, tiles and job queue design |
| chaiNNer-org/chaiNNer | GPL-3.0 | Model chaining and tiling |
| upscayl/upscayl | AGPL-3.0 | Simple one-purpose UX |
| darktable | GPL-3.0 | Scene-referred pipeline, tone mappers |

## Claude API facts used by the director

From the vision and structured-output documentation on the check date [V]. Load the `claude-api`
skill before writing code; it supersedes this section.

- No official Rust SDK yet (the `anthropic` crate name was transferred to Anthropic on
  2026-12-03 with nothing published): use `reqwest` against the Messages API and re-check.
- Images: JPEG, PNG, GIF, WebP; up to 8000×8000 px and 10 MB each. Cost is about
  `ceil(w/28) × ceil(h/28)` tokens; current models accept a long edge up to 2576 px. Pre-resize
  yourself so coordinates in the reply map back to known pixels.
- Structured outputs are the documented way to get a recipe back; schemas cannot be recursive
  and do not enforce numeric ranges, so the engine validates and clamps.

## Claude Code configuration sources

Ideas taken (not files): anthropics/skills (SKILL.md as a table of contents, references one level
deep, scripts that are run not read); obra/superpowers (descriptions say when to use, not how);
mattpocock/skills (orchestrator skills call discipline skills); artokun/comfyui-mcp (validate
before run, consent before spending); pbakaus/impeccable (deterministic detector paired with
model critique: the pattern behind `lint-image-code` and `visual-qa`). Anthropic's guidance:
keep CLAUDE.md under 200 lines, scope rules by path, one narrow job per subagent, give Claude a
check to run. Third-party skills and MCP servers are a supply-chain risk (a 2026 scan found a
third of public skills flawed): nothing third-party is installed in this project.

## Not verified

Every [M] licence and size above; WebView2-specific colour management; whether `ort` verifies
download hashes; prebuilt OpenVINO availability; real speed and memory on the two development
machines (measure with `/runtime-profile --bench` and the engine's own probe); current hosted
prices; the text of gated licences (FLUX 3 klein, SAM 3.1).
