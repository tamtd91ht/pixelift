---
paths:
  - "src-tauri/**"
  - "apps/**"
  - "src/**/*.{ts,tsx,svelte,vue,css}"
---

# Desktop app rules (Tauri: Rust core, web UI)

Pixelift is a Tauri application. Electron is not an option for this project. The Rust side owns
pixels, files, models and keys. The web side is a view.

## The boundary

- **All pixel work for results happens in Rust.** The UI never computes final pixels with canvas,
  CSS filters or WebGL. It may draw overlays (masks, crop, guides) and show previews the engine
  rendered.
- **No base64 pixels over IPC.** Commands exchange small data: handles, recipes, parameters,
  regions. Image bytes reach the webview through the asset or a custom protocol (for `<img>` and
  `fetch`) or a raw binary response. Progress and incremental previews stream over a channel.
- Commands are thin: validate, call the engine crate, map the error. Engine logic lives in the
  workspace crates so it is testable without a window and reusable by the CLI.
- Long work never blocks the UI or the command thread. Every long task is cancellable, reports
  progress, and newer preview requests supersede older ones.
- Errors cross the boundary as typed, serialisable values with a message a person can act on.

## Security

- Least privilege in capabilities and scopes: the webview gets only the commands and paths it
  needs. File access goes through user-chosen paths, not broad scopes.
- A strict content security policy; no remote scripts; no remote content in the main window.
- API keys and tokens stay in Rust (OS keychain). They are never sent to the webview, logged, or
  embedded in the bundle.
- Paths coming from the UI are validated in Rust before use.

## Colour in the preview

- The webview is a preview surface, not a reference display. The engine sends previews already
  converted and tagged (sRGB by default) so the browser's colour management does the right thing.
- Wide-gamut preview is an explicit feature, tested on a wide-gamut screen, not an accident of
  sending untagged data.
- What the user sees must match the export. A known difference (proxy resolution, soft-proofing
  off) is stated in the UI.

## What the user must always be able to do

- Compare before and after instantly (hold to see the original, and a split view), at fit and at
  100%.
- See the plan Claude proposed as plain steps, change any strength, switch a step off, undo.
- Know where their photo goes: a clear indication when a photo will be sent to Claude or to a
  hosted model, and a setting to forbid it.
- See which machine tier is active and when a result was limited by it.

## UI stack

React 19 + TypeScript (strict) + Vite, plain CSS, pnpm. Vietnamese UI. No component library and no
state library: keep it that way unless there is a concrete need.

- `src/lib/api.ts` is the only place that calls `invoke`. Outside Tauri it loads `src/lib/mock.ts`,
  so the whole UI runs in a browser with `pnpm dev`.
- `src/lib/types.ts` mirrors the Rust types by hand. When a command or a struct changes in
  `src-tauri/src`, change the type in the same commit. (Generating them is a wanted improvement.)
- The recipe and its undo history live in React (`useHistory`); the photo, the generative-edit
  revisions and all pixels live in Rust. A preview is always rendered by Rust from the recipe the
  UI sends.
- The masks the user paints travel to Rust as a small PNG in the request. That is the one place
  image data crosses the boundary inward; previews come back as raw RGBA bytes.
