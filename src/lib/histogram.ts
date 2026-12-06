import type { PreviewImage } from "./types";

export type Histogram = {
  r: Uint32Array;
  g: Uint32Array;
  b: Uint32Array;
  l: Uint32Array;
  /** Largest bin, ignoring the two end bins so clipping spikes do not flatten the graph. */
  peak: number;
  /** Share of sampled pixels with any channel at 0 / at 255, in percent. */
  clipShadowsPct: number;
  clipHighlightsPct: number;
};

const MAX_SAMPLES = 250_000;

/** Histogram of the displayed preview. Samples on a regular grid to stay well under a millisecond or two. */
export function computeHistogram(img: PreviewImage): Histogram {
  const r = new Uint32Array(256);
  const g = new Uint32Array(256);
  const b = new Uint32Array(256);
  const l = new Uint32Array(256);
  const total = img.width * img.height;
  const stride = Math.max(1, Math.ceil(Math.sqrt(total / MAX_SAMPLES)));
  const d = img.data;
  let n = 0;
  let lo = 0;
  let hi = 0;
  for (let y = 0; y < img.height; y += stride) {
    let i = y * img.width * 4;
    for (let x = 0; x < img.width; x += stride, i += stride * 4) {
      if (d[i + 3] === 0) continue; // fully transparent pixels carry no tone
      const R = d[i];
      const G = d[i + 1];
      const B = d[i + 2];
      r[R] += 1;
      g[G] += 1;
      b[B] += 1;
      // Rec. 709 luma on the encoded values: what a histogram conventionally shows.
      l[(R * 54 + G * 183 + B * 19) >> 8] += 1;
      if (R === 0 || G === 0 || B === 0) lo += 1;
      if (R === 255 || G === 255 || B === 255) hi += 1;
      n += 1;
    }
  }
  let peak = 1;
  for (let i = 1; i < 255; i++) {
    peak = Math.max(peak, r[i], g[i], b[i], l[i]);
  }
  return {
    r,
    g,
    b,
    l,
    peak,
    clipShadowsPct: n ? (lo / n) * 100 : 0,
    clipHighlightsPct: n ? (hi / n) * 100 : 0,
  };
}
