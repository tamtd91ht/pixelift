---
paths:
  - "models/**"
  - "crates/**/models/**"
  - "crates/**/inference/**"
  - "crates/**/providers/**"
  - "**/model-registry*"
---

# Models, weights and hosted providers

## Licence comes first

In late 2026 the licence, not the quality, decides which models Pixelift can ship. Many of the
strongest models forbid commercial use, and a repository's code licence often differs from the
licence of its weights.

- A model enters the registry only with: source URL, exact version or commit, sha256 of the
  weights, the **weights** licence (read from the licence text, not the repo badge), the licence
  of its training-data or base-model dependencies when stated, and the date it was checked.
- Non-commercial, research-only, revenue-capped or territory-restricted weights are not bundled or
  auto-downloaded. If one is worth offering, it is an opt-in the user installs after seeing the
  terms, and it is isolated behind a feature so it cannot become a silent default.
- GPL and AGPL projects are studied for ideas, not copied into the codebase or linked.
- When unsure, the answer is "not cleared" until the user decides. Use `/add-model`, which walks
  through the checks, and the `model-scout` agent for research.

## Weights are untrusted input

- Load only `.onnx` or `.safetensors`. Pickle-based formats (`.ckpt`, `.pth`, `.pt`, `.bin`) can
  run code when loaded and are never loaded by the app. Convert them offline in a sandbox.
- Verify sha256 against the registry before the first load; refuse on mismatch.
- Downloads come from the pinned URL over HTTPS, are resumable, and land in the user's model
  directory, never inside the repository. Weights are never committed to git.
- No third-party node packs, plugins or scripts are fetched and executed at run time.

## Choosing a model for a job

1. Is a model needed at all? Classical methods are deterministic, fast and cannot hallucinate.
2. Prefer fidelity-oriented models for real photos. GAN upscalers and diffusion restorers invent
   texture and change faces; they are for badly degraded sources, and at partial strength.
3. Every model call has a classical fallback, a strength control and a mask.
4. A new model must beat the current choice on the golden set, as judged by `/visual-qa` and the
   `photo-critic` agent, not by a benchmark table.

## Hosted generative models

- **Consent per photo.** A hosted call uploads the user's image. The app asks before the first
  upload of each photo (or follows an explicit standing preference) and shows which provider.
  During development, never upload a file from `workspace/in/` without the user saying so.
- Send the smallest crop that does the job, at the resolution the model works at. Strip EXIF and
  GPS from anything uploaded.
- One provider interface; providers are swappable. Record model id and version, prompt, seed,
  parameters, crop box, mask hash and cost with the edit. Hosted models change without notice:
  pin a dated version where the API offers one and re-run the goldens when it changes.
- Show the estimated cost before a batch and stop at the user's budget.
- Keys come from the OS keychain or environment, are never written to logs, recipes, the
  repository or the webview.
- The result is a proposal: it goes through the same composite, colour, blur and grain matching
  and the same QA as a local result.

## People and provenance

- No face swapping and no identity transfer onto another person. Edits to an identifiable person
  are limited to what the user asks for on their own photos; do not store face embeddings beyond
  the edit that needs them.
- Many face models (recognition and restoration) ship non-commercial weights. Check before use.
- An export that contains generated pixels says so in its metadata (IPTC digital source type, and
  Content Credentials when enabled), and keeps the original's metadata and credentials as the
  source. Do not copy "captured by camera" claims onto generated content.
