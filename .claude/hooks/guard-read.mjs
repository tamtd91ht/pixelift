// PreToolUse(Read): stop reads that can only waste context or fail.
//   - model weights and archives are binary: never useful to read;
//   - RAW / TIFF / PSD / HEIC / EXR / JXL / AVIF are not viewable by the Read tool:
//     point Claude at the inspect script, which writes a viewable preview;
//   - very large viewable images: ask for a preview instead of the full file.
import { statSync } from "node:fs";
import { readInput, norm, deny, failOpen } from "./lib.mjs";

const WEIGHTS = /\.(safetensors|ckpt|pt|pth|onnx|ort|gguf|bin|engine|trt|pb|tflite|npz|zip|7z|tar|gz)$/i;
const NOT_VIEWABLE =
  /\.(cr2|cr3|nef|nrw|arw|srf|sr2|dng|raf|orf|rw2|pef|srw|x3f|3fr|iiq|tif|tiff|psd|psb|heic|heif|exr|hdr|jxl|avif|bmp|ico|icns)$/i;
const VIEWABLE = /\.(png|jpe?g|webp|gif)$/i;
const MAX_VIEWABLE_BYTES = 24 * 1024 * 1024;

const PREVIEW_HINT =
  'Run `python .claude/skills/diagnose-image/scripts/inspect_image.py "<file>"` — it prints objective ' +
  "stats and writes a viewable preview (plus 100% crops) under workspace/qa/, then Read those PNGs.";

failOpen(() => {
  const input = readInput();
  const file = norm(input.tool_input?.file_path);
  if (!file) return;

  if (WEIGHTS.test(file)) {
    deny(
      `${file} is a binary model/archive file; reading it only burns context. ` +
        "Inspect it with a tool instead (file size, sha256, or an ONNX metadata dump via the CLI).",
    );
  }
  if (NOT_VIEWABLE.test(file)) {
    deny(`${file} is not a format the Read tool can display. ${PREVIEW_HINT}`);
  }
  if (VIEWABLE.test(file)) {
    let size = 0;
    try {
      size = statSync(file).size;
    } catch {
      return;
    }
    if (size > MAX_VIEWABLE_BYTES) {
      deny(
        `${file} is ${(size / 1048576).toFixed(0)} MB. The Read tool downsamples large images, so ` +
          `fine detail (noise, halos, skin texture) would be invisible anyway. ${PREVIEW_HINT}`,
      );
    }
  }
});
