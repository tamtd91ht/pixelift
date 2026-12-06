import type { PreviewFrame, PreviewImage } from "./types";

/**
 * Decode the binary preview format: u32 LE width, u32 LE height, then
 * width*height*4 bytes of straight-alpha sRGB RGBA8. Depending on the Tauri
 * version the payload arrives as ArrayBuffer, Uint8Array or a plain number[].
 */
export function decodePreview(raw: unknown): PreviewImage {
  let bytes: Uint8Array;
  if (raw instanceof ArrayBuffer) {
    bytes = new Uint8Array(raw);
  } else if (ArrayBuffer.isView(raw)) {
    bytes = new Uint8Array(raw.buffer, raw.byteOffset, raw.byteLength);
  } else if (Array.isArray(raw)) {
    bytes = Uint8Array.from(raw as number[]);
  } else {
    throw new Error("Dữ liệu xem trước không hợp lệ.");
  }
  if (bytes.byteLength < 8) throw new Error("Dữ liệu xem trước quá ngắn.");
  const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  const width = view.getUint32(0, true);
  const height = view.getUint32(4, true);
  const expected = width * height * 4;
  if (width === 0 || height === 0 || bytes.byteLength - 8 < expected) {
    throw new Error(`Dữ liệu xem trước không khớp kích thước ${width}×${height}.`);
  }
  // Copy into a fresh ArrayBuffer-backed clamped array (ImageData requires it).
  const data = new Uint8ClampedArray(expected);
  data.set(bytes.subarray(8, 8 + expected));
  return { width, height, data };
}

/** Put a decoded preview on an offscreen canvas so the viewer can drawImage it at any scale. */
export function toFrame(img: PreviewImage): PreviewFrame {
  const canvas = document.createElement("canvas");
  canvas.width = img.width;
  canvas.height = img.height;
  const ctx = canvas.getContext("2d");
  if (!ctx) throw new Error("Không tạo được canvas để hiển thị ảnh.");
  ctx.putImageData(new ImageData(img.data, img.width, img.height), 0, 0);
  return { ...img, canvas };
}
