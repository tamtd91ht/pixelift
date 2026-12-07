# Pixelift

A Windows desktop photo editor (Tauri 2 + Rust, Vietnamese UI). Goal: photos that are vivid, real
and natural. The quality bar is `.claude/rules/natural-look.md`; every decision serves it.

## How it works

**Claude is the director; the engine is the hands; other models are tools.**

1. The user opens a photo and types an instruction ("tăng sáng", "ghép người ở ảnh 2 vào bên trái").
2. Claude sees a downscaled view plus measured facts and returns a plan (structured output). It
   runs through the **Claude Code CLI** (`claude -p`, stream-json, `--json-schema`), signed in with
   the token from `claude setup-token` (`sk-ant-oat…`, passed as `CLAUDE_CODE_OAUTH_TOKEN`), or with
   the CLI's own login when no token is saved. This is the only way Pixelift talks to Claude:
   parametric **adjustments** (a recipe), a **local edit** (remove, insert from a reference photo,
   replace, blur or cut out the background, with boxes and a placement), and/or a **generative
   edit** prompt. It is a conversation: the last 12 messages about the open photo go back with each
   new one, and the plan's `ask` (reference_image, painted_mask, answer) becomes a button under the
   reply; the app adds `models` and `image_key` when those are what is missing.
3. Adjustments run locally in the Rust engine (linear light, deterministic, no GPU needed).
4. A local edit runs on this machine with the models in `pixelift-models` (downloaded once from
   Settings). Removal: matte the object in the box, add its cast shadow, MI-GAN fills a guide, then
   PatchMatch rebuilds every pixel from real patches of the photo. Insert: cut out, match light,
   colour and grain, add contact and cast shadow; Claude reviews the composite up to twice and may
   move it. The user can still move the inserted subject (`place_layer`) or change a background
   blur (`set_background_blur`, from the kept matte and the photo before the blur).
5. A generative edit goes to a hosted image model (Gemini, OpenAI or BFL, the user's key). The
   returned frame is never used whole: only the region the model changed is composited over the
   original full-resolution pixels, with colour and grain matched.
6. Without Claude Code or any key the app still works: manual sliders, offline "Tự động nâng cấp",
   "Xoá vùng đã tô" with the local models, export.

## Layout

| Path | What |
|---|---|
| `crates/pixelift-core` | Engine: decode (EXIF orientation, ICC to sRGB), ops, recipe, strip renderer, analysis and auto-plan, compositing, export, runtime probe |
| `crates/pixelift-director` | Claude planner: prompt, schema and plan parsing (`claude.rs`), run through the Claude Code CLI (`claude_code.rs`); image providers over raw HTTP via `reqwest` (`providers.rs`) |
| `crates/pixelift-models` | Local ONNX models (`ort`, DirectML/CPU): registry with hashes, download, BiRefNet lite matting, MI-GAN inpaint, and the tasks built on them (remove, insert, background) |
| `crates/pixelift-cli` | `pixelift-cli info / ops / auto / apply / composite / runtime` for testing the engine without a window |
| `src-tauri` | Desktop shell: commands, document state, keys (Windows Credential Manager), assistant flow |
| `src` | React + TypeScript UI. `src/lib/api.ts` is the only IPC gateway; `src/lib/mock.ts` runs the UI in a browser |
| `prompts/director-system.md` | Claude's system prompt (compiled into the binary) |
| `prompts/director-review.md` | Claude's review prompt: looks at an inserted subject and accepts or moves it |
| `.claude/reference/` | Dated research: repo landscape, provider API contracts |

## Commands

```bash
cargo test --workspace            # engine, director and app tests (no network)
cargo fmt --all && cargo clippy --workspace --all-targets
pnpm install && pnpm build        # type-check and bundle the UI
pnpm dev                          # UI in a browser against the mock backend (port 1420)
pnpm tauri dev                    # the real app with hot reload
pnpm tauri build                  # installer: target/release/bundle/nsis/Pixelift_<ver>_x64-setup.exe
cargo run -p pixelift-cli --release -- auto photo.jpg -o out.jpg --recipe-out out.json
python .claude/skills/visual-qa/scripts/compare.py before.jpg after.jpg --out qa/
```

## Hard rules

- The original file is never modified; export refuses to overwrite it. `workspace/in/` and
  `tests/golden/` are write-protected by a hook.
- All result pixels are computed in Rust, in linear light, f32. 8-bit exists only at decode and
  export. Radii are relative to image size so preview and export match.
- Every operation: pure and seeded, `strength` 0 returns the input exactly, safe to render in
  strips, declared in `ops::schema()` (the one schema the UI and Claude both read).
- A photo leaves the machine only when the user asks the assistant for something, and only as a
  downscaled, metadata-free copy. API keys stay in the OS credential store on the Rust side.
- No `unwrap`/`expect`/`panic!` in engine code. User-facing messages are Vietnamese.
- Claude is reached only through the Claude Code CLI with a `claude setup-token` token; do not add
  a direct Messages API path or another sign-in. Before changing the CLI call, check `claude --help`
  for the installed version.
- Before changing Claude prompt or schema code, load the `claude-api` skill. Before changing a provider call,
  re-read `.claude/reference/provider-apis.md` and the provider's docs.
- An image result is not done until before and after were looked at (`/visual-qa`).

## Machines (runtime tiers)

Detected at run time (`pixelift_core::runtime::probe`, and the SessionStart hook): T0 CPU only,
T1 under ~5.5 GB VRAM (the GTX 1050 3 GB machine), T2, T3. The engine is classical and runs the
same on every tier. Local models (`pixelift-models`) use DirectML only when there is a discrete
GPU, otherwise CPU (no arena allocator: it failed intermittently on the 16 GB laptop). A model
whose GPU run fails is remembered and goes straight to the CPU. CUDA is not available on the
Pascal card with current ONNX Runtime.
See `.claude/rules/runtime-tiers.md`.

## Not built yet

Crop/rotate, local masks and brushes for adjustments, heal, dehaze, skin tools, upscaling, face
restoration, a lighter matting model (BiRefNet lite needs about 6 GB free while it runs; the app
checks and refuses before that rather than crash), instance segmentation (removal mattes the salient thing in the box, so thin
structures crossing it can go too), RAW and HEIC input, 16-bit export, batch. Add operations with `/add-edit-operation`
and models with `/add-model`.

## State of verification

Engine and offline flows are tested and were checked visually on real photos. The Claude path was
run live on 2026-12-07 (Claude Code 2.1.337, setup-token, claude-opus-5-5): connection check and a
"tăng sáng" plan from the installed app. Local edits were run live from the installed app the
same day: Claude planned a removal (beach seaweed, about 50 s on T0 CPU) and an insert from a
reference photo with one review round (about 64 s), and `place_layer` moved the subject in about
2 s. Results were checked whole and at 100%. Known weak spot: the contact shadow on grass is faint. The conversation (history and `ask`) was run live the same day: a background request with no photo got a pick-a-photo answer, the follow-up with a photo replaced the background on this machine, and "làm mờ nền mới đó" was understood from the history. Matting keeps only the main subject: on an old portrait it dropped a side table and the chair legs. The image providers are written from the documentation
with offline request/response tests but have not been run against the live services (no keys on
the build machine). The first real call with each provider is the real test; fix the contract in `.claude/reference/provider-apis.md`
if a service disagrees.
