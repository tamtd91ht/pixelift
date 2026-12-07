// Browser-only stand-in for the Rust backend. Loaded with a dynamic import from
// api.ts when the page runs outside Tauri, so it never ships in the hot path of
// the desktop build. The pixel maths here is a rough approximation that exists
// only to make the sliders visibly do something; the real engine lives in Rust.

import type { Backend, DropEvent, Unlisten } from "./api";
import { fileExt, IMAGE_EXTENSIONS } from "./format";
import type {
  AiSettings,
  AssistantRequest,
  AssistantResult,
  DocInfo,
  ExportOptions,
  ExportProgress,
  ExportReport,
  ModelProgress,
  ModelsInfo,
  ModelStatus,
  OpSpec,
  Placement,
  PlanResult,
  PreviewImage,
  Recipe,
  RuntimeProfile,
  Stats,
  Step,
} from "./types";

const SAMPLE_PATH = "mock://sample/anh-mau.jpg";
export const MOCK_SAMPLE_PATH = SAMPLE_PATH;
const PREVIEW_LONG_EDGE = 1600;

const MOCK_MODELS: Array<Omit<ModelStatus, "installed" | "device">> = [
  {
    id: "matting",
    label: "Tách chủ thể (BiRefNet lite)",
    purpose: "Tách người hoặc vật khỏi nền.",
    file: "birefnet_lite.onnx",
    bytes: 224_005_088,
    licence: "MIT",
    source: "github.com/ZhengPeng7/BiRefNet",
  },
  {
    id: "inpaint",
    label: "Dựng lại vùng xoá (MI-GAN)",
    purpose: "Lấp vùng vừa xoá bằng nền hợp lý.",
    file: "migan_pipeline_v2.onnx",
    bytes: 28_079_181,
    licence: "MIT",
    source: "github.com/Picsart-AI-Research/MI-GAN",
  },
];

const DEFAULT_PLACEMENT: Placement = {
  x: 0.5,
  foot_y: 0.95,
  height: 0.5,
  flip: false,
  light_x: 0,
  shadow: 0.5,
  harmonize: 0.7,
  ev: 0,
  warmth: 0,
};

const SCHEMA: OpSpec[] = [
  {
    op: "levels",
    label: "Điểm đen / điểm trắng",
    group: "light",
    description: "Kéo giãn dải tông để ảnh có đen thật và trắng thật.",
    params: [
      { name: "black", label: "Điểm đen", min: 0, max: 30, default: 0, step: 0.5 },
      { name: "white", label: "Điểm trắng", min: 70, max: 100, default: 100, step: 0.5 },
    ],
  },
  {
    op: "white_balance",
    label: "Cân bằng trắng",
    group: "color",
    description: "Chỉnh ám màu: ấm/lạnh và xanh lục/đỏ tím.",
    params: [
      { name: "temp", label: "Nhiệt độ", min: -100, max: 100, default: 0, step: 1 },
      { name: "tint", label: "Sắc thái", min: -100, max: 100, default: 0, step: 1 },
    ],
  },
  {
    op: "exposure",
    label: "Phơi sáng",
    group: "light",
    description: "Độ sáng tổng thể, tính theo bước khẩu (EV).",
    params: [{ name: "ev", label: "EV", min: -3, max: 3, default: 0, step: 0.05 }],
  },
  {
    op: "highlights",
    label: "Vùng sáng",
    group: "light",
    description: "Lấy lại chi tiết ở vùng sáng.",
    params: [{ name: "amount", label: "Mức", min: -100, max: 100, default: 0, step: 1 }],
  },
  {
    op: "shadows",
    label: "Vùng tối",
    group: "light",
    description: "Mở chi tiết trong vùng tối.",
    params: [{ name: "amount", label: "Mức", min: -100, max: 100, default: 0, step: 1 }],
  },
  {
    op: "contrast",
    label: "Tương phản",
    group: "light",
    description: "Độ tương phản tổng thể quanh tông trung tính.",
    params: [{ name: "amount", label: "Mức", min: -100, max: 100, default: 0, step: 1 }],
  },
  {
    op: "vibrance",
    label: "Độ rực",
    group: "color",
    description: "Tăng màu ở vùng còn nhạt, giữ nguyên vùng đã đậm và màu da.",
    params: [{ name: "amount", label: "Mức", min: -100, max: 100, default: 0, step: 1 }],
  },
  {
    op: "saturation",
    label: "Độ bão hoà",
    group: "color",
    description: "Tăng giảm đều toàn bộ màu.",
    params: [{ name: "amount", label: "Mức", min: -100, max: 100, default: 0, step: 1 }],
  },
  {
    op: "denoise",
    label: "Khử nhiễu",
    group: "detail",
    description: "Giảm nhiễu hạt (độ sáng) và nhiễu màu.",
    params: [
      { name: "luma", label: "Nhiễu sáng", min: 0, max: 100, default: 0, step: 1 },
      { name: "chroma", label: "Nhiễu màu", min: 0, max: 100, default: 0, step: 1 },
    ],
  },
  {
    op: "clarity",
    label: "Độ trong",
    group: "detail",
    description: "Tương phản cục bộ ở tông trung tính.",
    params: [{ name: "amount", label: "Mức", min: -100, max: 100, default: 0, step: 1 }],
  },
  {
    op: "sharpen",
    label: "Làm nét",
    group: "detail",
    description: "Làm nét chi tiết nhỏ.",
    params: [
      { name: "amount", label: "Mức", min: 0, max: 100, default: 0, step: 1 },
      { name: "radius", label: "Bán kính", min: 0.5, max: 3, default: 1, step: 0.1 },
    ],
  },
  {
    op: "grain",
    label: "Hạt phim",
    group: "effects",
    description: "Thêm hạt mịn để ảnh có chất liệu tự nhiên.",
    params: [
      { name: "amount", label: "Mức", min: 0, max: 100, default: 0, step: 1 },
      { name: "size", label: "Cỡ hạt", min: 0.5, max: 3, default: 1, step: 0.1 },
    ],
  },
];

// ---------------------------------------------------------------------------
// Small helpers

function delay(ms: number): Promise<void> {
  return new Promise((resolve) => window.setTimeout(resolve, ms));
}

function make2d(width: number, height: number): {
  canvas: HTMLCanvasElement;
  ctx: CanvasRenderingContext2D;
} {
  const canvas = document.createElement("canvas");
  canvas.width = width;
  canvas.height = height;
  const ctx = canvas.getContext("2d", { willReadFrequently: true });
  if (!ctx) throw new Error("Trình duyệt không hỗ trợ canvas 2D.");
  return { canvas, ctx };
}

/** Deterministic per-pixel noise in [-1, 1). */
function hashNoise(x: number, y: number, seed: number): number {
  let h = (Math.imul(x, 374761393) + Math.imul(y, 668265263) + Math.imul(seed | 0, 362437)) | 0;
  h = Math.imul(h ^ (h >>> 13), 1274126177);
  h ^= h >>> 16;
  return (h >>> 0) / 2147483648 - 1;
}

const SRGB_TO_LIN = new Float32Array(256);
const LIN_TO_SRGB = new Float32Array(4097);
for (let i = 0; i < 256; i++) {
  const c = i / 255;
  SRGB_TO_LIN[i] = c <= 0.04045 ? c / 12.92 : Math.pow((c + 0.055) / 1.055, 2.4);
}
for (let i = 0; i <= 4096; i++) {
  const c = i / 4096;
  LIN_TO_SRGB[i] = c <= 0.0031308 ? c * 12.92 : 1.055 * Math.pow(c, 1 / 2.4) - 0.055;
}

function encode(lin: number): number {
  const c = lin <= 0 ? 0 : lin >= 1 ? 1 : lin;
  return LIN_TO_SRGB[(c * 4096 + 0.5) | 0];
}

// ---------------------------------------------------------------------------
// Synthetic test photo: deliberately a little dark, flat and warm so that the
// auto plan has something to fix.

function makeSamplePhoto(): PreviewImage {
  const W = 1200;
  const H = 800;
  const { ctx } = make2d(W, H);

  const sky = ctx.createLinearGradient(0, 0, 0, H * 0.62);
  sky.addColorStop(0, "#2f6fb5");
  sky.addColorStop(0.7, "#9cc4e4");
  sky.addColorStop(1, "#f1dfc2");
  ctx.fillStyle = sky;
  ctx.fillRect(0, 0, W, H);

  // Sun and a few soft clouds.
  const sun = ctx.createRadialGradient(900, 210, 0, 900, 210, 150);
  sun.addColorStop(0, "rgba(255,250,230,1)");
  sun.addColorStop(0.25, "rgba(255,238,190,0.75)");
  sun.addColorStop(1, "rgba(255,230,170,0)");
  ctx.fillStyle = sun;
  ctx.fillRect(700, 20, 420, 400);
  ctx.fillStyle = "rgba(255,255,255,0.75)";
  const clouds: Array<[number, number, number]> = [
    [220, 150, 70],
    [300, 135, 90],
    [390, 160, 60],
    [620, 90, 55],
    [690, 100, 40],
  ];
  for (const [cx, cy, r] of clouds) {
    ctx.beginPath();
    ctx.ellipse(cx, cy, r * 1.5, r * 0.5, 0, 0, Math.PI * 2);
    ctx.fill();
  }

  // Far and near mountain ridges.
  const ridge = (base: number, amp: number, freq: number, colour: string, phase: number) => {
    ctx.fillStyle = colour;
    ctx.beginPath();
    ctx.moveTo(0, H);
    for (let x = 0; x <= W; x += 8) {
      const y =
        base -
        amp * (0.6 * Math.sin(x * freq + phase) + 0.3 * Math.sin(x * freq * 2.7 + phase * 2) + 0.1 * Math.sin(x * freq * 7.1));
      ctx.lineTo(x, y);
    }
    ctx.lineTo(W, H);
    ctx.closePath();
    ctx.fill();
  };
  ridge(470, 90, 0.006, "#6f88a8", 0.4);
  ridge(520, 70, 0.009, "#4c6a6e", 2.1);
  ridge(580, 40, 0.013, "#3f5f3c", 4.0);

  // Meadow.
  const field = ctx.createLinearGradient(0, 560, 0, H);
  field.addColorStop(0, "#5f8a3a");
  field.addColorStop(1, "#2c4a1f");
  ctx.fillStyle = field;
  ctx.fillRect(0, 590, W, H - 590);

  // Lake reflecting the sky.
  ctx.fillStyle = "#5d93c2";
  ctx.beginPath();
  ctx.ellipse(430, 680, 260, 48, 0, 0, Math.PI * 2);
  ctx.fill();

  // A small house, a tree and a few flowers: saturated colours to judge vibrance.
  ctx.fillStyle = "#e8e0d0";
  ctx.fillRect(840, 560, 130, 80);
  ctx.fillStyle = "#b5462f";
  ctx.beginPath();
  ctx.moveTo(825, 562);
  ctx.lineTo(905, 505);
  ctx.lineTo(985, 562);
  ctx.closePath();
  ctx.fill();
  ctx.fillStyle = "#3a2a1c";
  ctx.fillRect(892, 596, 26, 44);
  ctx.fillStyle = "#4a3320";
  ctx.fillRect(1058, 560, 14, 90);
  ctx.fillStyle = "#2f6b2c";
  ctx.beginPath();
  ctx.arc(1065, 530, 58, 0, Math.PI * 2);
  ctx.fill();
  const flowers = ["#e23d5a", "#f2b632", "#f4f1e6", "#a858c9", "#ef7d2d"];
  for (let i = 0; i < 90; i++) {
    const fx = (hashNoise(i, 1, 7) * 0.5 + 0.5) * W;
    const fy = 700 + (hashNoise(i, 2, 7) * 0.5 + 0.5) * 90;
    ctx.fillStyle = flowers[i % flowers.length];
    ctx.beginPath();
    ctx.arc(fx, fy, 2.5 + (fy - 700) / 30, 0, Math.PI * 2);
    ctx.fill();
  }

  const img = ctx.getImageData(0, 0, W, H);
  const d = img.data;
  // Degrade: lower contrast, underexpose, warm cast, sensor-like noise.
  for (let y = 0, i = 0; y < H; y++) {
    for (let x = 0; x < W; x++, i += 4) {
      const n = hashNoise(x, y, 11) * 9;
      d[i] = 26 + d[i] * 0.6 + 8 + n;
      d[i + 1] = 26 + d[i + 1] * 0.6 + 2 + n * 0.9;
      d[i + 2] = 26 + d[i + 2] * 0.6 - 8 + hashNoise(x, y, 12) * 9;
    }
  }
  return { width: W, height: H, data: new Uint8ClampedArray(d) };
}

async function decodeFile(file: File): Promise<{ preview: PreviewImage; width: number; height: number }> {
  let bitmap: ImageBitmap;
  try {
    bitmap = await createImageBitmap(file);
  } catch {
    throw `Không đọc được tệp "${file.name}" (bản giả lập trong trình duyệt chỉ mở được JPEG, PNG, WebP, BMP).`;
  }
  const scale = Math.min(1, PREVIEW_LONG_EDGE / Math.max(bitmap.width, bitmap.height));
  const w = Math.max(1, Math.round(bitmap.width * scale));
  const h = Math.max(1, Math.round(bitmap.height * scale));
  const { ctx } = make2d(w, h);
  ctx.imageSmoothingQuality = "high";
  ctx.drawImage(bitmap, 0, 0, w, h);
  const data = ctx.getImageData(0, 0, w, h).data;
  const out = { preview: { width: w, height: h, data: new Uint8ClampedArray(data) }, width: bitmap.width, height: bitmap.height };
  bitmap.close();
  return out;
}

// ---------------------------------------------------------------------------
// Measurements and the offline plan

function measure(img: PreviewImage): Stats & { has_alpha: boolean } {
  const hist = new Uint32Array(256);
  const d = img.data;
  let n = 0;
  let sumL = 0;
  let sumC = 0;
  let sumA = 0;
  let sumB = 0;
  let lo = 0;
  let hi = 0;
  let alpha = false;
  for (let i = 0; i < d.length; i += 16) {
    const r = d[i];
    const g = d[i + 1];
    const b = d[i + 2];
    if (d[i + 3] < 255) alpha = true;
    const l = (r * 54 + g * 183 + b * 19) >> 8;
    hist[l] += 1;
    sumL += l;
    sumC += Math.max(r, g, b) - Math.min(r, g, b);
    sumA += r - g;
    sumB += (r + g) / 2 - b;
    if (l <= 2) lo += 1;
    if (l >= 253) hi += 1;
    n += 1;
  }
  const pct = (p: number): number => {
    const target = n * p;
    let acc = 0;
    for (let i = 0; i < 256; i++) {
      acc += hist[i];
      if (acc >= target) return (i / 255) * 100;
    }
    return 100;
  };
  return {
    l_mean: (sumL / n / 255) * 100,
    l_p1: pct(0.01),
    l_p50: pct(0.5),
    l_p99: pct(0.99),
    clip_highlights_pct: (hi / n) * 100,
    clip_shadows_pct: (lo / n) * 100,
    chroma_mean: (sumC / n / 255) * 100,
    noise_sigma: 1.8,
    cast_a: (sumA / n / 255) * 100,
    cast_b: (sumB / n / 255) * 100,
    has_alpha: alpha,
  };
}

function hintsFor(s: Stats): string[] {
  const hints: string[] = [];
  if (s.l_p50 < 40) hints.push("Ảnh hơi tối: tông trung bình nằm dưới mức thường thấy.");
  if (s.l_p50 > 68) hints.push("Ảnh hơi sáng: tông trung bình cao hơn mức thường thấy.");
  if (s.l_p99 - s.l_p1 < 70) hints.push("Tương phản thấp: dải tông chưa trải hết từ đen đến trắng.");
  if (s.clip_highlights_pct > 0.5) hints.push("Một phần vùng sáng đã cháy, chi tiết ở đó không thể lấy lại.");
  if (s.clip_shadows_pct > 0.5) hints.push("Một phần vùng tối đã bết đen.");
  if (s.chroma_mean < 18) hints.push("Màu sắc nhạt, có thể tăng độ rực một cách vừa phải.");
  if (s.cast_b > 4) hints.push("Ảnh ngả ấm (vàng); cân bằng trắng có thể cần kéo về phía lạnh.");
  if (s.cast_b < -4) hints.push("Ảnh ngả lạnh (xanh); cân bằng trắng có thể cần kéo về phía ấm.");
  if (hints.length === 0) hints.push("Ảnh cân đối; chỉ cần tinh chỉnh nhẹ.");
  return hints;
}

function autoPlan(s: Stats, seed: number): PlanResult {
  const steps: Step[] = [];
  const add = (op: string, params: Record<string, number>, why: string, strength = 1) =>
    steps.push({ op, params, strength, enabled: true, why });

  // Deliberately conservative: recover only part of the unused range.
  const black = Math.min(10, Math.max(0, Math.round(s.l_p1 * 0.45 * 2) / 2));
  const white = Math.max(88, Math.min(100, Math.round((100 - (100 - s.l_p99) * 0.45) * 2) / 2));
  if (black > 1 || white < 98) {
    add("levels", { black, white }, "Dải tông chưa chạm đen và trắng; kéo giãn để ảnh có chiều sâu mà không cắt mất chi tiết.");
  }
  if (Math.abs(s.cast_b) > 4) {
    const temp = Math.max(-40, Math.min(40, Math.round(-s.cast_b * 2.2)));
    add(
      "white_balance",
      { temp, tint: 0 },
      s.cast_b > 0
        ? "Ảnh ngả vàng; đưa nhiệt độ màu về phía lạnh để trắng ra trắng."
        : "Ảnh ngả xanh; làm ấm lại để màu trung tính hơn.",
    );
  }
  const ev = Math.max(-1, Math.min(1, Math.round(((50 - s.l_p50) / 45) * 20) / 20));
  if (Math.abs(ev) >= 0.1) {
    add("exposure", { ev }, ev > 0 ? "Tông trung bình hơi tối; nâng sáng nhẹ." : "Tông trung bình hơi sáng; hạ nhẹ.");
  }
  add("shadows", { amount: 18 }, "Mở nhẹ vùng tối để thấy chi tiết ở tiền cảnh.");
  add("highlights", { amount: -15 }, "Giữ chi tiết mây và vùng trời sáng.");
  add("contrast", { amount: 10 }, "Thêm chút tương phản cho ảnh bớt phẳng.", 0.9);
  if (s.chroma_mean < 30) {
    add("vibrance", { amount: 14 }, "Màu còn nhạt; tăng độ rực ở vùng chưa bão hoà, không đẩy quá tay.");
  }
  add("sharpen", { amount: 25, radius: 1 }, "Làm nét nhẹ để chi tiết rõ hơn khi xem ở kích thước thật.", 0.8);
  return {
    recipe: { version: 1, intent: "Tự động: cân bằng tông và màu, giữ vẻ tự nhiên", seed, steps },
    summary:
      "Kéo giãn dải tông, cân lại màu và mở nhẹ vùng tối. Các mức chỉnh được giữ vừa phải để ảnh trông như một tấm chụp tốt chứ không như đã qua bộ lọc.",
    cannot_fix: [],
    source: "auto",
  };
}

// ---------------------------------------------------------------------------
// Approximate renderer

function effective(step: Step | undefined, name: string, def: number): number {
  if (!step || !step.enabled) return def;
  const v = step.params[name];
  if (typeof v !== "number") return def;
  return def + (v - def) * Math.max(0, Math.min(1, step.strength));
}

function render(src: PreviewImage, recipe: Recipe): PreviewImage {
  const find = (op: string): Step | undefined => recipe.steps.find((s) => s.op === op);
  const black = effective(find("levels"), "black", 0) / 100;
  const white = effective(find("levels"), "white", 100) / 100;
  const temp = effective(find("white_balance"), "temp", 0) / 100;
  const tint = effective(find("white_balance"), "tint", 0) / 100;
  const gain = Math.pow(2, effective(find("exposure"), "ev", 0));
  const hl = effective(find("highlights"), "amount", 0) / 100;
  const sh = effective(find("shadows"), "amount", 0) / 100;
  const con = effective(find("contrast"), "amount", 0) / 100;
  const vib = effective(find("vibrance"), "amount", 0) / 100;
  const sat = effective(find("saturation"), "amount", 0) / 100;
  const grain = effective(find("grain"), "amount", 0) / 100;
  const grainSize = Math.max(0.5, effective(find("grain"), "size", 1));

  const rGain = gain * (1 + 0.3 * temp) * (1 + 0.1 * tint);
  const gGain = gain * (1 - 0.2 * tint);
  const bGain = gain * (1 - 0.3 * temp) * (1 + 0.1 * tint);
  const range = Math.max(0.05, white - black);
  const conK = con >= 0 ? 1 + con * 0.8 : 1 + con * 0.6;

  const s = src.data;
  const out = new Uint8ClampedArray(s.length);
  const W = src.width;
  const H = src.height;
  for (let y = 0, i = 0; y < H; y++) {
    for (let x = 0; x < W; x++, i += 4) {
      // Exposure and white balance act on linear light.
      let r = encode(SRGB_TO_LIN[s[i]] * rGain);
      let g = encode(SRGB_TO_LIN[s[i + 1]] * gGain);
      let b = encode(SRGB_TO_LIN[s[i + 2]] * bGain);

      r = (r - black) / range;
      g = (g - black) / range;
      b = (b - black) / range;

      let Y = 0.2126 * r + 0.7152 * g + 0.0722 * b;
      Y = Y < 0 ? 0 : Y > 1 ? 1 : Y;
      // Tone: shadows weight falls off above mid-grey, highlights weight below it.
      const ws = (1 - Y) * (1 - Y);
      const wh = Y * Y;
      const tone = sh * 0.35 * ws * (1 - ws * 0.4) + hl * 0.3 * wh;
      // Contrast pivots on mid-grey.
      const Y2 = 0.5 + (Y + tone - 0.5) * conK;
      const dY = Y2 - Y;
      r += dY;
      g += dY;
      b += dY;

      if (vib !== 0 || sat !== 0) {
        const mx = r > g ? (r > b ? r : b) : g > b ? g : b;
        const mn = r < g ? (r < b ? r : b) : g < b ? g : b;
        const cur = mx - mn;
        const k = (1 + sat) * (1 + vib * (1 - Math.min(1, cur * 1.6)));
        const L = 0.2126 * r + 0.7152 * g + 0.0722 * b;
        r = L + (r - L) * k;
        g = L + (g - L) * k;
        b = L + (b - L) * k;
      }

      if (grain > 0) {
        const n = hashNoise((x / grainSize) | 0, (y / grainSize) | 0, recipe.seed) * grain * 0.12;
        r += n;
        g += n;
        b += n;
      }

      out[i] = r * 255 + 0.5;
      out[i + 1] = g * 255 + 0.5;
      out[i + 2] = b * 255 + 0.5;
      out[i + 3] = s[i + 3];
    }
  }
  return { width: W, height: H, data: out };
}

// ---------------------------------------------------------------------------
// File pickers (hidden <input type=file>) and token paths

const files = new Map<string, File>();
let fileCounter = 0;

function registerFile(file: File): string {
  fileCounter += 1;
  const token = `mock://file/${fileCounter}/${file.name}`;
  files.set(token, file);
  return token;
}

function pickFile(accept: string): Promise<string | null> {
  return new Promise((resolve) => {
    const input = document.createElement("input");
    input.type = "file";
    input.accept = accept;
    input.hidden = true;
    const finish = (value: string | null) => {
      input.remove();
      resolve(value);
    };
    input.addEventListener("change", () => {
      const f = input.files && input.files[0];
      finish(f ? registerFile(f) : null);
    });
    input.addEventListener("cancel", () => finish(null));
    document.body.appendChild(input);
    input.click();
  });
}

function downloadText(name: string, text: string): void {
  const url = URL.createObjectURL(new Blob([text], { type: "application/json" }));
  const a = document.createElement("a");
  a.href = url;
  a.download = name;
  document.body.appendChild(a);
  a.click();
  a.remove();
  window.setTimeout(() => URL.revokeObjectURL(url), 1000);
}

// ---------------------------------------------------------------------------

/** `original` is the file as opened ("Trước"); `base` is what recipes render from and changes with generative edits. */
type MockDoc = { info: DocInfo; original: PreviewImage; base: PreviewImage; undo: PreviewImage[] };

function loadMask(base64: string): Promise<HTMLImageElement> {
  return new Promise((resolve, reject) => {
    const img = new Image();
    img.onload = () => resolve(img);
    img.onerror = () => reject("Không đọc được mặt nạ vùng chỉnh sửa.");
    img.src = `data:image/png;base64,${base64}`;
  });
}

/**
 * Fake "generative edit": paints a clearly visible figure into the base image.
 * With a mask the figure is confined to the white area of the mask.
 */
async function fakeGenerate(
  base: PreviewImage,
  maskBase64: string | null,
  revision: number,
): Promise<{ image: PreviewImage; changedPct: number }> {
  const { width: W, height: H } = base;
  const paint = make2d(W, H);
  const c = paint.ctx;
  // Stripes plus a simple standing figure, so the change is obvious anywhere a mask may be.
  const hue = (revision * 67) % 360;
  if (maskBase64) {
    c.fillStyle = `hsl(${hue} 55% 55%)`;
    c.fillRect(0, 0, W, H);
    c.strokeStyle = `hsl(${hue} 60% 35%)`;
    c.lineWidth = 6;
    for (let x = -H; x < W; x += 28) {
      c.beginPath();
      c.moveTo(x, 0);
      c.lineTo(x + H, H);
      c.stroke();
    }
  } else {
    const cx = W * (0.18 + 0.12 * ((revision - 1) % 5));
    const feet = H * 0.9;
    const tall = H * 0.42;
    c.fillStyle = `hsl(${hue} 45% 38%)`;
    c.beginPath();
    c.ellipse(cx, feet - tall * 0.42, tall * 0.16, tall * 0.42, 0, 0, Math.PI * 2);
    c.fill();
    c.fillStyle = "#d9b08c";
    c.beginPath();
    c.arc(cx, feet - tall * 0.92, tall * 0.1, 0, Math.PI * 2);
    c.fill();
  }
  if (maskBase64) {
    const mask = await loadMask(maskBase64);
    // Turn the black/white mask into alpha (luminance -> alpha), then keep paint only inside it.
    const m = make2d(W, H);
    m.ctx.drawImage(mask, 0, 0, W, H);
    const md = m.ctx.getImageData(0, 0, W, H);
    for (let i = 0; i < md.data.length; i += 4) md.data[i + 3] = md.data[i];
    m.ctx.putImageData(md, 0, 0);
    c.globalCompositeOperation = "destination-in";
    c.drawImage(m.canvas, 0, 0);
  }
  const p = c.getImageData(0, 0, W, H).data;
  const out = new Uint8ClampedArray(base.data);
  let changed = 0;
  for (let i = 0; i < out.length; i += 4) {
    const a = p[i + 3] / 255;
    if (a === 0) continue;
    changed += 1;
    out[i] = p[i] * a + out[i] * (1 - a);
    out[i + 1] = p[i + 1] * a + out[i + 1] * (1 - a);
    out[i + 2] = p[i + 2] * a + out[i + 2] * (1 - a);
  }
  return { image: { width: W, height: H, data: out }, changedPct: (changed / (W * H)) * 100 };
}

export function createMockBackend(): Backend {
  let doc: MockDoc | null = null;
  const keys = new Set<string>();
  const models: Record<string, string> = {};
  let imageProvider = "mock-banana";
  const PROVIDERS = [
    {
      id: "mock-banana",
      label: "Model sinh ảnh A (giả lập)",
      default_model: "image-a-1",
      note: "Chỉnh sửa theo chỉ dẫn, giữ bố cục tốt.",
      key_url: "https://example.com/provider-a/keys",
    },
    {
      id: "mock-flux",
      label: "Model sinh ảnh B (giả lập)",
      default_model: "image-b-pro",
      note: "Mạnh về xoá vật thể và vẽ lại theo vùng chọn.",
      key_url: "https://example.com/provider-b/api-keys",
    },
  ];
  const settings = (): AiSettings => ({
    claude: {
      key_set: true,
      token: keys.has("claude") ? "sk-ant-oat01-…mock" : null,
      cli_path: "C:\\mock\\claude.exe",
      models: [
        { id: "opus", hint: "Giỏi nhất" },
        { id: "sonnet", hint: "Cân bằng" },
        { id: "haiku", hint: "Nhanh nhất" },
      ],
      model: models["claude"] ?? "",
      default_model: "opus",
    },
    image_provider: imageProvider,
    providers: PROVIDERS.map((p) => ({ ...p, key_set: keys.has(p.id), model: models[p.id] ?? "" })),
  });
  const refreshInfo = (d: MockDoc): DocInfo => {
    const { has_alpha, ...stats } = measure(d.base);
    d.info = { ...d.info, has_alpha, stats, hints: hintsFor(stats), revision: (d.info.revision ?? 0) + 1, ai_edits: d.undo.length };
    return structuredClone(d.info);
  };
  const progressListeners = new Set<(p: ExportProgress) => void>();
  const modelListeners = new Set<(p: ModelProgress) => void>();
  const stageListeners = new Set<(stage: string) => void>();
  const installed = new Set<string>();
  const cancelled = new Set<string>();

  const requireDoc = (): MockDoc => {
    if (!doc) throw "Chưa mở ảnh nào.";
    return doc;
  };

  const profile = (): RuntimeProfile => ({
    tier: "T1",
    tier_label: "Giả lập trong trình duyệt (không có engine Rust)",
    gpus: [{ name: "GPU giả lập", vram_mb: 4096 }],
    adapters: ["CPU"],
    cpu: "CPU giả lập",
    cores: navigator.hardwareConcurrency || 4,
    ram_gb: 16,
    claude_key_set: true,
    version: "0.1.0-mock",
  });

  return {
    isMock: true,

    async opsSchema() {
      await delay(30);
      return structuredClone(SCHEMA);
    },

    async openImage(path) {
      await delay(120);
      let original: PreviewImage;
      let width: number;
      let height: number;
      let fileName: string;
      let format: string;
      let exif: Record<string, string> = {};
      if (path === SAMPLE_PATH) {
        original = makeSamplePhoto();
        // Pretend the preview is a proxy of a larger capture.
        width = 6000;
        height = 4000;
        fileName = "anh-mau.jpg";
        format = "JPEG";
        exif = {
          Make: "Pixelift",
          Model: "Máy ảnh giả lập",
          LensModel: "35mm F1.8",
          FNumber: "f/8",
          ExposureTime: "1/250",
          ISO: "200",
          FocalLength: "35 mm",
          DateTimeOriginal: "2026:06:14 17:42:10",
        };
      } else {
        const file = files.get(path);
        if (!file) throw `Không tìm thấy tệp: ${path}`;
        if (!IMAGE_EXTENSIONS.includes(fileExt(file.name)) && !file.type.startsWith("image/")) {
          throw `Định dạng không được hỗ trợ: ${file.name}`;
        }
        const decoded = await decodeFile(file);
        original = decoded.preview;
        width = decoded.width;
        height = decoded.height;
        fileName = file.name;
        format = fileExt(file.name).toUpperCase().replace("JPG", "JPEG") || "?";
      }
      const m = measure(original);
      const { has_alpha, ...stats } = m;
      const info: DocInfo = {
        path,
        file_name: fileName,
        width,
        height,
        megapixels: (width * height) / 1e6,
        format,
        bit_depth: 8,
        icc: null,
        has_alpha,
        exif,
        preview_width: original.width,
        preview_height: original.height,
        stats,
        hints: hintsFor(stats),
        revision: 0,
        ai_edits: 0,
      };
      doc = { info, original, base: original, undo: [] };
      return structuredClone(info);
    },

    async previewOriginal() {
      const d = requireDoc();
      return { ...d.original, data: new Uint8ClampedArray(d.original.data) };
    },

    async renderPreview(recipe) {
      const d = requireDoc();
      // Yield first so the UI thread can paint the slider before the heavy loop.
      await delay(0);
      return render(d.base, recipe);
    },

    async autoEnhance() {
      const d = requireDoc();
      await delay(350);
      return autoPlan(d.info.stats, 1234);
    },

    async assistantRequest(request: AssistantRequest, recipe): Promise<AssistantResult> {
      const d = requireDoc();
      const hasClaude = true;
      const hasImage = keys.has(imageProvider);
      if (!hasClaude && !hasImage) throw "Chưa có khoá API nào. Hãy thêm khoá trong phần Cài đặt.";
      const wish = request.instruction.trim();
      if (!wish) throw "Hãy mô tả điều bạn muốn làm với ảnh.";
      await delay(1500);

      if (/sáng|tối|màu|trong|tương phản|nét/i.test(wish)) {
        if (!hasClaude) {
          return {
            kind: "none",
            message: "Yêu cầu này là chỉnh tông/màu, cần Claude để lập kế hoạch. Hãy cài Claude Code.",
            plan: null,
            info: null,
            provider: null,
            model: null,
            changed_area_pct: null,
            needs_models: [],
            layer: null,
            blur: null,
            device: null,
            asks: [],
          };
        }
        const plan = autoPlan(measure(d.base), recipe.seed);
        const steps = plan.recipe.steps.map((s) =>
          s.op === "vibrance"
            ? { ...s, params: { amount: 20 }, why: "Bạn muốn ảnh sống động hơn; tăng độ rực nhưng dừng trước khi màu trông giả." }
            : s,
        );
        steps.push({
          op: "grain",
          params: { amount: 8, size: 1 },
          strength: 1,
          enabled: true,
          why: "Một lớp hạt rất mịn giúp vùng trời chuyển tông mượt và có chất liệu ảnh thật.",
        });
        return {
          kind: "adjust",
          message: `(Giả lập) Yêu cầu "${wish}" chỉ cần chỉnh tông và màu, không phải vẽ lại ảnh.`,
          plan: {
            recipe: { ...plan.recipe, intent: wish, steps },
            summary: "Cân lại tông và màu, tăng độ rực có kiểm soát, thêm hạt mịn.",
            cannot_fix: ["Vùng mặt trời đã cháy trắng, không thể khôi phục chi tiết bằng chỉnh tông."],
            source: "claude",
          },
          info: null,
          provider: null,
          model: null,
          changed_area_pct: null,
          needs_models: [],
          layer: null,
          blur: null,
          device: null,
          asks: [],
        };
      }

      // Like Claude: an insert or a new background needs a photo to take it from.
      const wantsPhoto = /ghép|thay nền|đổi nền|phông/i.test(wish) && !/làm mờ|xoá nền|xóa nền|trong suốt/i.test(wish);
      if (wantsPhoto && request.reference_paths.length === 0) {
        return {
          kind: "none",
          message:
            "(Giả lập) Tôi cần một ảnh để lấy nội dung từ đó. Bạn chọn ảnh mẫu (ví dụ một phông nền hay ảnh có người cần ghép), tôi sẽ làm ngay trên máy.",
          plan: null,
          info: null,
          provider: null,
          model: null,
          changed_area_pct: null,
          needs_models: [],
          layer: null,
          blur: null,
          device: null,
          asks: ["reference_image"],
        };
      }

      if (/xoá|xóa|ghép|nền|phông/i.test(wish) || request.reference_paths.length > 0) {
        const isInsert = /ghép/i.test(wish);
        const isBlur = /làm mờ/i.test(wish);
        const missing = MOCK_MODELS.filter((m) => !installed.has(m.id) && (m.id === "matting" || /xoá|xóa/i.test(wish))).map(
          (m) => m.id,
        );
        if (missing.length > 0) {
          return {
            kind: "local",
            message: "(Giả lập) Việc này chạy bằng model trên máy, nhưng model chưa được tải. Mở Cài đặt › Model trên máy để tải.",
            plan: null,
            info: null,
            provider: null,
            model: null,
            changed_area_pct: null,
            needs_models: missing,
            layer: null,
            blur: null,
            device: null,
            asks: ["models"],
          };
        }
        for (const stage of ["Claude đang xem ảnh…", "Đang tách chủ thể…", "Đang dựng lại vùng…"]) {
          for (const cb of stageListeners) cb(stage);
          await delay(600);
        }
        const gen = await fakeGenerate(d.base, request.mask_png_base64, d.undo.length + 1);
        d.undo.push(d.base);
        d.base = gen.image;
        return {
          kind: "local",
          message: !/xoá|xóa|ghép|nền|phông/i.test(wish)
            ? `(Giả lập) Đã dùng ảnh bạn gửi${request.history.length > 0 ? " cho việc đã bàn ở trên" : ""}.`
            : isInsert
            ? "(Giả lập) Đã ghép chủ thể ở ảnh tham chiếu vào bên trái, khớp ánh sáng và thêm bóng đổ."
            : `(Giả lập) Đã thực hiện "${wish}" bằng model trên máy.`,
          plan: null,
          info: refreshInfo(d),
          provider: null,
          model: null,
          changed_area_pct: null,
          needs_models: [],
          layer: isInsert ? { ...DEFAULT_PLACEMENT, x: 0.28 } : null,
          blur: isBlur ? 0.6 : null,
          device: "CPU",
          asks: [],
        };
      }

      if (!hasImage) {
        return {
          kind: "none",
          message: "(Giả lập) Chưa có khoá dịch vụ tạo ảnh nên phần vẽ nội dung mới chưa thực hiện. Có ảnh mẫu thì đính kèm để làm ngay trên máy, không cần khoá; hoặc nhập khoá trong Cài đặt.",
          plan: null,
          info: null,
          provider: null,
          model: null,
          changed_area_pct: null,
          needs_models: [],
          layer: null,
          blur: null,
          device: null,
          asks: ["image_key"],
        };
      }
      const gen = await fakeGenerate(d.base, request.mask_png_base64, d.undo.length + 1);
      d.undo.push(d.base);
      d.base = gen.image;
      const provider = PROVIDERS.find((p) => p.id === imageProvider);
      const refs = request.reference_paths.length;
      return {
        kind: "generate",
        message:
          `(Giả lập) Đã vẽ lại một phần ảnh theo yêu cầu "${wish}"` +
          (refs > 0 ? `, dùng ${refs} ảnh tham chiếu` : "") +
          (request.mask_png_base64 ? ", chỉ trong vùng bạn đã tô." : "."),
        plan: null,
        info: refreshInfo(d),
        provider: provider ? provider.label : imageProvider,
        model: models[imageProvider] || (provider ? provider.default_model : null),
        changed_area_pct: gen.changedPct,
        needs_models: [],
        layer: null,
        blur: null,
        device: null,
        asks: [],
      };
    },

    async modelsStatus(): Promise<ModelsInfo> {
      await delay(60);
      return {
        models: MOCK_MODELS.map((m) => ({ ...m, installed: installed.has(m.id), device: installed.has(m.id) ? "CPU" : null })),
        folder: "C:\Users\(giả lập)\AppData\Local\Pixelift\models",
        gpu_note: null,
      };
    },

    async modelDownload(id) {
      const spec = MOCK_MODELS.find((m) => m.id === id);
      if (!spec) throw `Không có model "${id}".`;
      cancelled.delete(id);
      const steps = 20;
      for (let i = 1; i <= steps; i++) {
        await delay(120);
        if (cancelled.has(id)) throw "Đã huỷ tải model.";
        for (const cb of modelListeners) cb({ id, done: Math.round((spec.bytes * i) / steps), total: spec.bytes });
      }
      installed.add(id);
    },

    async modelCancel(id) {
      cancelled.add(id);
    },

    async modelRemove(id) {
      await delay(60);
      installed.delete(id);
    },

    async placeLayer(placement) {
      const d = requireDoc();
      await delay(400);
      return { info: refreshInfo(d), placement, note: "(Giả lập) Đã ghép lại chủ thể." };
    },

    async setBackgroundBlur(amount) {
      const d = requireDoc();
      await delay(300);
      return { info: refreshInfo(d), amount: Math.min(1, Math.max(0, amount)) };
    },

    async removePainted(maskPngBase64) {
      const d = requireDoc();
      if (!installed.has("matting") || !installed.has("inpaint")) throw "Cần tải model trên máy trước (Cài đặt › Model trên máy).";
      for (const stage of ["Đang tách vật trong vùng tô…", "Đang dựng lại nền…"]) {
        for (const cb of stageListeners) cb(stage);
        await delay(700);
      }
      const gen = await fakeGenerate(d.base, maskPngBase64, d.undo.length + 1);
      d.undo.push(d.base);
      d.base = gen.image;
      return { info: refreshInfo(d), message: "(Giả lập) Đã xoá vật trong vùng tô và dựng lại nền bằng chính kết cấu của ảnh." };
    },

    async onModelProgress(cb): Promise<Unlisten> {
      modelListeners.add(cb);
      return () => modelListeners.delete(cb);
    },

    async onAssistantStage(cb): Promise<Unlisten> {
      stageListeners.add(cb);
      return () => stageListeners.delete(cb);
    },

    async aiUndo() {
      const d = requireDoc();
      await delay(150);
      const prev = d.undo.pop();
      if (!prev) throw "Không có chỉnh sửa AI nào để hoàn tác.";
      d.base = prev;
      return refreshInfo(d);
    },

    async exportImage(_recipe, path, options: ExportOptions): Promise<ExportReport> {
      const d = requireDoc();
      const started = performance.now();
      const total = 24;
      for (let done = 1; done <= total; done++) {
        await delay(60);
        for (const cb of progressListeners) cb({ done, total });
      }
      const long = Math.max(d.info.width, d.info.height);
      const scale = options.long_edge ? options.long_edge / long : 1;
      const width = Math.max(1, Math.round(d.info.width * scale));
      const height = Math.max(1, Math.round(d.info.height * scale));
      const bpp = options.format === "png" ? 2.2 : options.format === "webp" ? 0.25 : 0.1 + options.quality / 250;
      return {
        path,
        width,
        height,
        bytes: Math.round(width * height * bpp),
        millis: performance.now() - started,
      };
    },

    async runtimeProfile() {
      await delay(40);
      return profile();
    },

    async aiSettings() {
      await delay(40);
      return settings();
    },

    async setProviderKey(provider, key) {
      await delay(200);
      if (key === "") {
        keys.delete(provider);
        return;
      }
      if (key.trim().length < 8) throw "Khoá API không hợp lệ (quá ngắn).";
      keys.add(provider);
    },

    async setAiOptions(provider, newModels) {
      await delay(120);
      if (!PROVIDERS.some((p) => p.id === provider)) throw `Không có nhà cung cấp "${provider}".`;
      imageProvider = provider;
      for (const [k, v] of Object.entries(newModels)) models[k] = v.trim();
    },

    async claudeCheck() {
      await delay(600);
      return { model: models["claude"] || "opus", via: keys.has("claude") ? "token" : "cli" };
    },

    async claudeSetupToken() {
      await delay(100);
    },

    async saveRecipe(path, recipe) {
      downloadText(path, JSON.stringify(recipe, null, 2));
    },

    async loadRecipe(path) {
      const file = files.get(path);
      if (!file) throw `Không tìm thấy tệp: ${path}`;
      let parsed: unknown;
      try {
        parsed = JSON.parse(await file.text());
      } catch {
        throw "Tệp công thức không phải JSON hợp lệ.";
      }
      if (!parsed || typeof parsed !== "object" || !Array.isArray((parsed as { steps?: unknown }).steps)) {
        throw "Tệp không phải công thức Pixelift.";
      }
      return parsed as Recipe;
    },

    pickImage: () => pickFile(IMAGE_EXTENSIONS.map((e) => `.${e}`).join(",")),
    pickRecipeToOpen: () => pickFile(".json,application/json"),
    // No native save dialog in a browser: accept the suggested name as-is.
    pickRecipeSavePath: async (defaultPath) => defaultPath,
    pickExportPath: async (defaultPath) => defaultPath,

    async onExportProgress(cb): Promise<Unlisten> {
      progressListeners.add(cb);
      return () => progressListeners.delete(cb);
    },

    async onFileDrop(cb: (e: DropEvent) => void): Promise<Unlisten> {
      const hasFiles = (e: DragEvent) => !!e.dataTransfer && Array.from(e.dataTransfer.types).includes("Files");
      const over = (e: DragEvent) => {
        if (!hasFiles(e)) return;
        e.preventDefault();
        cb({ type: "hover" });
      };
      const leave = (e: DragEvent) => {
        // Only when the pointer actually leaves the window.
        if (e.relatedTarget === null) cb({ type: "leave" });
      };
      const drop = (e: DragEvent) => {
        if (!hasFiles(e)) return;
        e.preventDefault();
        const list = e.dataTransfer ? Array.from(e.dataTransfer.files) : [];
        if (list.length === 0) cb({ type: "leave" });
        else cb({ type: "drop", paths: list.map(registerFile) });
      };
      window.addEventListener("dragover", over);
      window.addEventListener("dragleave", leave);
      window.addEventListener("drop", drop);
      return () => {
        window.removeEventListener("dragover", over);
        window.removeEventListener("dragleave", leave);
        window.removeEventListener("drop", drop);
      };
    },
  };
}
