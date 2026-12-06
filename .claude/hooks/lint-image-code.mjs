// PostToolUse(Write|Edit): deterministic checks for the image-specific mistakes that compile fine,
// pass unit tests, and quietly make photos worse. Feedback only — it never blocks.
//
// Scope: Rust sources under crates/ and src-tauri/. Each finding names the rule in
// .claude/rules/ that explains it. Silence a deliberate case with a trailing comment:
//     // pixelift-allow: <rule-id> <reason>
import { readFileSync } from "node:fs";
import { spawnSync } from "node:child_process";
import { readInput, relToProject, norm, addContext, failOpen } from "./lib.mjs";

const RULES = [
  {
    id: "drops-depth-or-alpha",
    re: /\.(to|into)_(rgb8|rgba8|luma8|luma_alpha8)\s*\(/,
    msg: "converts to 8-bit (and rgb8/luma8 drop alpha). The engine works in linear f32 RGBA; convert to 8-bit only in the export encoder, with dithering.",
  },
  {
    id: "decode-without-metadata",
    re: /\bimage::(open|load_from_memory|load)\s*\(|ImageReader::open\s*\(/,
    msg: "plain decode ignores EXIF orientation and the embedded ICC profile. Go through the engine's decode entry point so orientation is applied and the profile is carried to export.",
  },
  {
    id: "nearest-resample",
    re: /FilterType::Nearest|ResizeAlg::Nearest|Interpolation::Nearest/,
    msg: "nearest-neighbour resampling on photographic data causes aliasing. Use Lanczos3/CatmullRom in linear light (premultiplied alpha); nearest is only for masks that must stay binary.",
  },
  {
    id: "truncating-cast",
    re: /\)\s*as\s+u(8|16)\b|\b[a-z_]+\s*\*\s*(255|65535)(\.0?)?\s*\)?\s*as\s+u(8|16)\b/,
    msg: "`as u8`/`as u16` truncates toward zero (a systematic darkening of half a level). Round first: `(v * 255.0 + 0.5) as u8` or `.round()`, after clamping.",
  },
  {
    id: "gamma-space-math",
    re: /\b(blur|gaussian|resize|blend|composite|unsharp|convolve|mix|lerp)\w*\s*\([^)]*\b(srgb|rgb8|rgba8|u8)\b/i,
    msg: "filtering/blending appears to run on gamma-encoded 8-bit data. Blur, resize, blend and sharpen must run in linear light or they shift brightness and darken edges.",
  },
  {
    id: "default-jpeg-quality",
    re: /ImageFormat::Jpeg|JpegEncoder::new\s*\(/,
    msg: "JPEG written with the default encoder settings (quality 75, 4:2:0). Export must take explicit quality and chroma subsampling from the export preset and re-attach ICC + EXIF.",
  },
  {
    id: "hardcoded-device",
    re: /CUDAExecutionProvider|DirectMLExecutionProvider|OpenVINOExecutionProvider|TensorRTExecutionProvider|\bdevice_id\s*\(\s*\d/,
    msg: "execution provider chosen in place. Providers are selected once by the runtime module from the probed capability profile; everything else asks it for a session. See runtime-tiers.",
    skip: /(^|\/)runtime(\/|\.rs$)/,
  },
  {
    id: "unseeded-random",
    re: /\bthread_rng\s*\(|\brand::rng\s*\(|\brand::random\b|from_entropy\s*\(|from_os_rng\s*\(/,
    msg: "unseeded randomness makes an edit irreproducible. Grain, dither and sampling take a seed stored in the edit recipe.",
  },
  {
    id: "panic-in-engine",
    re: /\.unwrap\s*\(\s*\)|\.expect\s*\(|\bpanic!\s*\(|\btodo!\s*\(|\bunimplemented!\s*\(/,
    msg: "panics in engine/IPC code crash the app on a user's odd file. Return a typed error; a corrupt or exotic image is an expected input.",
    skip: /(^|\/)(tests?|benches|examples)\/|_test\.rs$|\/build\.rs$/,
    max: 1,
  },
  {
    id: "unsafe-weights",
    re: /\.(ckpt|pth|pt|pkl|bin)"/,
    msg: "pickle-based weight formats can execute code on load. Ship and load only .onnx or .safetensors, verified against the sha256 in the model registry.",
  },
  {
    id: "base64-pixels-over-ipc",
    re: /base64::|general_purpose::STANDARD|to_data_url|data:image\//,
    msg: "pixels sent to the webview as base64 are slow and inflate memory by a third. Serve image bytes through the custom protocol / raw binary IPC response, and pass handles in commands.",
    only: /(^|\/)src-tauri\//,
  },
];

const IN_TEST_MODULE = /#\[cfg\(test\)\]/;

failOpen(() => {
  const input = readInput();
  const abs = norm(input.tool_input?.file_path);
  const rel = relToProject(abs, input);
  if (!rel || !/\.rs$/.test(rel)) return;
  if (!/^(crates|src-tauri|apps)\//.test(rel)) return;

  let text;
  try {
    text = readFileSync(abs, "utf8");
  } catch {
    return;
  }
  const lines = text.split(/\r?\n/);
  const testStart = lines.findIndex((l) => IN_TEST_MODULE.test(l));
  const findings = [];

  for (const rule of RULES) {
    if (rule.skip && rule.skip.test(rel)) continue;
    if (rule.only && !rule.only.test(rel)) continue;
    let hits = 0;
    for (let i = 0; i < lines.length; i++) {
      if (testStart !== -1 && i > testStart) break; // unit-test module at the bottom of the file
      const line = lines[i];
      if (/^\s*\/\//.test(line)) continue;
      if (line.includes(`pixelift-allow: ${rule.id}`)) continue;
      if (i > 0 && lines[i - 1].includes(`pixelift-allow: ${rule.id}`)) continue;
      if (!rule.re.test(line)) continue;
      hits++;
      if (hits <= (rule.max ?? 2)) findings.push(`  ${rel}:${i + 1} [${rule.id}] ${rule.msg}`);
    }
    if (hits > (rule.max ?? 2)) findings.push(`  ${rel}: [${rule.id}] ${hits - (rule.max ?? 2)} more occurrence(s)`);
  }

  // Formatting drift, if rustfmt is installed. Check only: rewriting the file behind Claude's back
  // would invalidate the edit it just made.
  let fmt = "";
  try {
    const r = spawnSync("rustfmt", ["--check", "--edition", "2024", "--color", "never", abs], {
      encoding: "utf8",
      timeout: 8000,
      windowsHide: true,
    });
    if (r.status === 1) fmt = `  ${rel}: not rustfmt-clean — run \`cargo fmt\` before finishing.`;
  } catch {
    /* rustfmt missing: skip */
  }

  if (!findings.length && !fmt) return;
  const body = [
    "[pixelift image-code checks] Review these before moving on (fix, or mark deliberate cases with `// pixelift-allow: <rule-id> <reason>`):",
    ...findings,
    fmt,
  ]
    .filter(Boolean)
    .join("\n");
  addContext("PostToolUse", body);
});
