// The optional "area allowed to change" mask. It lives on a canvas at preview
// pixel size: painted pixels are opaque, everything else is transparent. The
// viewer draws it as a translucent red overlay; the backend receives a
// black/white PNG.

export const MASK_COLOUR = "#ff4136";

export function createMask(width: number, height: number): HTMLCanvasElement {
  const canvas = document.createElement("canvas");
  canvas.width = width;
  canvas.height = height;
  return canvas;
}

/** Paint (or erase) a round-capped segment in mask pixel coordinates. */
export function paintSegment(
  mask: HTMLCanvasElement,
  x0: number,
  y0: number,
  x1: number,
  y1: number,
  size: number,
  erase: boolean,
): void {
  const ctx = mask.getContext("2d");
  if (!ctx) return;
  ctx.save();
  ctx.globalCompositeOperation = erase ? "destination-out" : "source-over";
  ctx.strokeStyle = MASK_COLOUR;
  ctx.fillStyle = MASK_COLOUR;
  ctx.lineWidth = size;
  ctx.lineCap = "round";
  ctx.lineJoin = "round";
  ctx.beginPath();
  if (x0 === x1 && y0 === y1) {
    ctx.arc(x0, y0, size / 2, 0, Math.PI * 2);
    ctx.fill();
  } else {
    ctx.moveTo(x0, y0);
    ctx.lineTo(x1, y1);
    ctx.stroke();
  }
  ctx.restore();
}

export function clearMask(mask: HTMLCanvasElement): void {
  const ctx = mask.getContext("2d");
  if (ctx) ctx.clearRect(0, 0, mask.width, mask.height);
}

/** Share of the mask that is painted, 0..100. */
export function maskCoveragePct(mask: HTMLCanvasElement): number {
  const ctx = mask.getContext("2d");
  if (!ctx || mask.width === 0 || mask.height === 0) return 0;
  const d = ctx.getImageData(0, 0, mask.width, mask.height).data;
  let n = 0;
  for (let i = 3; i < d.length; i += 4) if (d[i] > 127) n += 1;
  return (n / (mask.width * mask.height)) * 100;
}

/**
 * Export as PNG (base64, no data-URL prefix): white where painted, black
 * elsewhere, same pixel size as the preview. Returns null when nothing is painted.
 */
export function maskToPngBase64(mask: HTMLCanvasElement): string | null {
  if (maskCoveragePct(mask) === 0) return null;
  const out = document.createElement("canvas");
  out.width = mask.width;
  out.height = mask.height;
  const ctx = out.getContext("2d");
  if (!ctx) return null;
  // Recolour the painted pixels to white, then put black behind them.
  ctx.drawImage(mask, 0, 0);
  ctx.globalCompositeOperation = "source-in";
  ctx.fillStyle = "#ffffff";
  ctx.fillRect(0, 0, out.width, out.height);
  ctx.globalCompositeOperation = "destination-over";
  ctx.fillStyle = "#000000";
  ctx.fillRect(0, 0, out.width, out.height);
  const url = out.toDataURL("image/png");
  const comma = url.indexOf(",");
  return comma >= 0 ? url.slice(comma + 1) : null;
}
