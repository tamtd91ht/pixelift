// SessionStart: tell Claude which machine it is on, so it picks tools that can actually run here.
// Pixelift is developed on more than one machine (a CPU-only laptop and a 3 GB NVIDIA desktop);
// nothing about the hardware may be assumed or hard-coded. See .claude/rules/runtime-tiers.md.
//
// Prints one short block of context. Never prints secret values, only whether a key is set.
import { spawnSync } from "node:child_process";
import { existsSync } from "node:fs";
import os from "node:os";
import { readInput, projectDir, addContext, failOpen } from "./lib.mjs";

function run(cmd, args, timeout = 4000) {
  try {
    const r = spawnSync(cmd, args, { encoding: "utf8", timeout, windowsHide: true });
    return r.status === 0 ? String(r.stdout || "").trim() : "";
  } catch {
    return "";
  }
}

function has(cmd) {
  const finder = process.platform === "win32" ? "where.exe" : "which";
  return run(finder, [cmd], 2000) !== "";
}

function nvidia() {
  const out = run("nvidia-smi", [
    "--query-gpu=name,memory.total,memory.free,driver_version",
    "--format=csv,noheader,nounits",
  ]);
  if (!out) return [];
  return out
    .split(/\r?\n/)
    .map((l) => l.split(",").map((s) => s.trim()))
    .filter((p) => p.length >= 3)
    .map(([name, total, free, driver]) => ({
      name,
      vramMb: Number(total) || 0,
      freeMb: Number(free) || 0,
      driver: driver || "?",
    }));
}

function otherAdapters() {
  if (process.platform !== "win32") return [];
  const out = run("powershell.exe", [
    "-NoProfile",
    "-NonInteractive",
    "-Command",
    "(Get-CimInstance Win32_VideoController).Name -join '|'",
  ]);
  return out ? out.split("|").map((s) => s.trim()).filter(Boolean) : [];
}

function tierFor(gpus) {
  const best = gpus.reduce((m, g) => Math.max(m, g.vramMb), 0);
  if (best >= 15000) return ["T3 gpu-high", "local diffusion editing is possible"];
  if (best >= 5500) return ["T2 gpu-mid", "quantised diffusion is possible; one model in VRAM at a time"];
  if (best > 0)
    return [
      "T1 gpu-lite",
      "small ONNX models on GPU with small tiles; NO local diffusion; fall back to CPU on out-of-memory",
    ];
  return ["T0 cpu", "classical processing plus small ONNX models on CPU/iGPU; NO local diffusion"];
}

failOpen(() => {
  const input = readInput();
  const root = projectDir(input);
  const gpus = nvidia();
  const adapters = otherAdapters();
  const [tier, meaning] = tierFor(gpus);
  const ramGb = (os.totalmem() / 1073741824).toFixed(1);
  const cpu = os.cpus();

  const tools = ["cargo", "rustfmt", "node", "pnpm", "python", "magick", "vips", "exiftool", "ffmpeg"]
    .map((t) => `${t}:${has(t) ? "yes" : "no"}`)
    .join(" ");

  const keys = ["ANTHROPIC_API_KEY", "FAL_KEY", "BFL_API_KEY", "REPLICATE_API_TOKEN", "GEMINI_API_KEY"]
    .map((k) => `${k}:${process.env[k] ? "set" : "unset"}`)
    .join(" ");

  const gpuLine = gpus.length
    ? gpus.map((g) => `${g.name} ${g.vramMb} MB VRAM (${g.freeMb} MB free, driver ${g.driver})`).join("; ")
    : "no NVIDIA GPU";

  const lines = [
    "[pixelift runtime probe]",
    `tier: ${tier} — ${meaning}`,
    `gpu: ${gpuLine}`,
    `display adapters: ${adapters.join(", ") || "unknown"}`,
    `cpu: ${cpu[0]?.model?.trim() || "unknown"} x${cpu.length}; ram: ${ramGb} GB; os: ${process.platform} ${os.release()}`,
    `tools: ${tools}`,
    `provider keys (presence only): ${keys}`,
    `cargo workspace: ${existsSync(root + "/Cargo.toml") ? "present" : "not created yet"}`,
    "Choose algorithms, model sizes and tile sizes for THIS tier. Hosted generative models are opt-in " +
      "per request and need the user's consent because the photo leaves the machine. " +
      "Deeper probe (ONNX Runtime providers): python .claude/skills/runtime-profile/scripts/probe_runtime.py",
  ];
  addContext("SessionStart", lines.join("\n"));
});
