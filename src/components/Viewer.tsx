import {
  forwardRef,
  useCallback,
  useEffect,
  useImperativeHandle,
  useRef,
  useState,
  type KeyboardEvent as ReactKeyboardEvent,
  type PointerEvent as ReactPointerEvent,
} from "react";
import { clamp } from "../lib/recipe";
import { paintSegment } from "../lib/mask";
import type { PreviewFrame } from "../lib/types";

export type ZoomInfo = { percent: number; fit: boolean };

export type ViewerHandle = {
  fit: () => void;
  actual: () => void;
  zoomBy: (factor: number) => void;
};

export type BrushState = { size: number; erase: boolean };

type Props = {
  /** Changes when another image is opened: the view goes back to "fit". */
  docId: number;
  rendered: PreviewFrame | null;
  original: PreviewFrame | null;
  showOriginal: boolean;
  split: boolean;
  busy: boolean;
  showProxyNote: boolean;
  mask: HTMLCanvasElement | null;
  /** Bumped whenever the mask pixels change outside the viewer (clear, new image). */
  maskVersion: number;
  /** Non-null while the mask brush is the active tool. */
  brush: BrushState | null;
  onMaskPainted: () => void;
  onZoomChange: (z: ZoomInfo) => void;
};

/**
 * All view maths is in *device pixels*: the canvas backing store matches the
 * element's device-pixel box, and an image pixel (x, y) lands on canvas pixel
 * (tx + x * scale, ty + y * scale). scale === 1 therefore means one preview
 * pixel per physical screen pixel, which is what "100%" shows.
 */
type View = { fit: boolean; scale: number; tx: number; ty: number };

const MAX_SCALE = 32;
const FIT_PADDING_CSS = 20;
const CHECKER_CSS = 8;

function isTypingTarget(t: EventTarget | null): boolean {
  if (!(t instanceof HTMLElement)) return false;
  if (t.isContentEditable || t.tagName === "TEXTAREA" || t.tagName === "SELECT") return true;
  if (t instanceof HTMLInputElement) return t.type !== "range" && t.type !== "checkbox" && t.type !== "radio";
  return false;
}

export const Viewer = forwardRef<ViewerHandle, Props>(function Viewer(props, ref) {
  const {
    docId,
    rendered,
    original,
    showOriginal,
    split,
    busy,
    showProxyNote,
    mask,
    maskVersion,
    brush,
    onMaskPainted,
    onZoomChange,
  } = props;

  const wrapRef = useRef<HTMLDivElement>(null);
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const cursorRef = useRef<HTMLDivElement>(null);
  const view = useRef<View>({ fit: true, scale: 1, tx: 0, ty: 0 });
  const raf = useRef(0);
  const checker = useRef<{ dpr: number; pattern: CanvasPattern } | null>(null);
  const lastZoom = useRef<ZoomInfo>({ percent: 0, fit: true });
  const spaceHeld = useRef(false);
  const drag = useRef<
    | { kind: "pan"; x: number; y: number }
    | { kind: "paint"; x: number; y: number }
    | null
  >(null);
  const [splitFrac, setSplitFrac] = useState(0.5);
  const [panning, setPanning] = useState(false);

  // Everything draw() needs, readable without re-creating callbacks.
  const live = useRef({ rendered, original, showOriginal, split, splitFrac, mask, brush, onZoomChange, onMaskPainted });
  live.current = { rendered, original, showOriginal, split, splitFrac, mask, brush, onZoomChange, onMaskPainted };

  const imageSize = (): { iw: number; ih: number } | null => {
    const img = live.current.rendered ?? live.current.original;
    return img ? { iw: img.width, ih: img.height } : null;
  };

  const fitScale = (W: number, H: number, iw: number, ih: number): number => {
    const pad = FIT_PADDING_CSS * (window.devicePixelRatio || 1);
    const s = Math.min((W - 2 * pad) / iw, (H - 2 * pad) / ih, 1); // never enlarge to fit
    return Math.max(s, 0.01);
  };

  /** Keep the image centred when smaller than the viewport, otherwise never show a gap at an edge. */
  const constrain = (v: View, W: number, H: number, iw: number, ih: number) => {
    if (v.fit) v.scale = fitScale(W, H, iw, ih);
    const w = iw * v.scale;
    const h = ih * v.scale;
    v.tx = w <= W ? (W - w) / 2 : clamp(v.tx, W - w, 0);
    v.ty = h <= H ? (H - h) / 2 : clamp(v.ty, H - h, 0);
  };

  const draw = useCallback(() => {
    raf.current = 0;
    const canvas = canvasRef.current;
    if (!canvas) return;
    const ctx = canvas.getContext("2d");
    if (!ctx) return;
    const W = canvas.width;
    const H = canvas.height;
    const st = live.current;
    ctx.setTransform(1, 0, 0, 1, 0, 0);
    ctx.clearRect(0, 0, W, H);
    const size = imageSize();
    if (!size || W === 0 || H === 0) return;
    const { iw, ih } = size;
    const v = view.current;
    constrain(v, W, H, iw, ih);

    // At >= 100% snap to whole device pixels and switch smoothing off so
    // preview pixels stay hard-edged; below 100% let the browser resample.
    const crisp = v.scale >= 1;
    const dx = Math.round(v.tx);
    const dy = Math.round(v.ty);
    const dw = Math.max(1, Math.round(iw * v.scale));
    const dh = Math.max(1, Math.round(ih * v.scale));
    ctx.imageSmoothingEnabled = !crisp;
    ctx.imageSmoothingQuality = "high";

    // Checkerboard shows through transparent pixels.
    const dpr = window.devicePixelRatio || 1;
    if (!checker.current || checker.current.dpr !== dpr) {
      const c = Math.max(2, Math.round(CHECKER_CSS * dpr));
      const tile = document.createElement("canvas");
      tile.width = tile.height = c * 2;
      const t = tile.getContext("2d");
      if (t) {
        t.fillStyle = "#5a5a5a";
        t.fillRect(0, 0, c * 2, c * 2);
        t.fillStyle = "#737373";
        t.fillRect(0, 0, c, c);
        t.fillRect(c, c, c, c);
        const pattern = ctx.createPattern(tile, "repeat");
        if (pattern) checker.current = { dpr, pattern };
      }
    }
    if (checker.current) {
      ctx.fillStyle = checker.current.pattern;
      ctx.fillRect(dx, dy, dw, dh);
    }

    const after = st.rendered ?? st.original;
    const before = st.original ?? st.rendered;
    if (!after || !before) return;
    if (st.showOriginal) {
      ctx.drawImage(before.canvas, dx, dy, dw, dh);
    } else if (st.split) {
      const sx = Math.round(st.splitFrac * W);
      ctx.save();
      ctx.beginPath();
      ctx.rect(0, 0, sx, H);
      ctx.clip();
      ctx.drawImage(before.canvas, dx, dy, dw, dh);
      ctx.restore();
      ctx.save();
      ctx.beginPath();
      ctx.rect(sx, 0, W - sx, H);
      ctx.clip();
      ctx.drawImage(after.canvas, dx, dy, dw, dh);
      ctx.restore();
    } else {
      ctx.drawImage(after.canvas, dx, dy, dw, dh);
    }

    if (st.mask && !st.showOriginal) {
      ctx.globalAlpha = 0.45;
      ctx.drawImage(st.mask, dx, dy, dw, dh);
      ctx.globalAlpha = 1;
    }

    const zoom: ZoomInfo = { percent: Math.round(v.scale * 100), fit: v.fit };
    if (zoom.percent !== lastZoom.current.percent || zoom.fit !== lastZoom.current.fit) {
      lastZoom.current = zoom;
      st.onZoomChange(zoom);
    }
  }, []);

  const requestDraw = useCallback(() => {
    if (raf.current === 0) raf.current = requestAnimationFrame(draw);
  }, [draw]);

  useEffect(() => () => cancelAnimationFrame(raf.current), []);

  // Size the backing store to the element's device-pixel box so the canvas is never resampled by CSS.
  useEffect(() => {
    const wrap = wrapRef.current;
    const canvas = canvasRef.current;
    if (!wrap || !canvas) return;
    const ro = new ResizeObserver((entries) => {
      const entry = entries[entries.length - 1];
      const dpr = window.devicePixelRatio || 1;
      const box = entry.devicePixelContentBoxSize?.[0];
      const w = box ? box.inlineSize : Math.round(entry.contentRect.width * dpr);
      const h = box ? box.blockSize : Math.round(entry.contentRect.height * dpr);
      if (canvas.width !== w || canvas.height !== h) {
        canvas.width = w;
        canvas.height = h;
      }
      // Draw synchronously: resizing clears the canvas and a frame's delay would flicker.
      cancelAnimationFrame(raf.current);
      draw();
    });
    try {
      ro.observe(wrap, { box: "device-pixel-content-box" });
    } catch {
      ro.observe(wrap);
    }
    return () => ro.disconnect();
  }, [draw]);

  useEffect(() => {
    view.current.fit = true;
    requestDraw();
  }, [docId, requestDraw]);

  useEffect(requestDraw, [rendered, original, showOriginal, split, splitFrac, mask, maskVersion, brush, requestDraw]);

  /** Change scale keeping the canvas point (px, py) over the same image pixel. */
  const zoomTo = useCallback(
    (target: number, px?: number, py?: number) => {
      const canvas = canvasRef.current;
      const size = imageSize();
      if (!canvas || !size) return;
      const v = view.current;
      const W = canvas.width;
      const H = canvas.height;
      constrain(v, W, H, size.iw, size.ih);
      const minScale = Math.min(fitScale(W, H, size.iw, size.ih), 1) * 0.25;
      const next = clamp(target, minScale, MAX_SCALE);
      const cx = px ?? W / 2;
      const cy = py ?? H / 2;
      v.tx = cx - ((cx - v.tx) * next) / v.scale;
      v.ty = cy - ((cy - v.ty) * next) / v.scale;
      v.scale = next;
      v.fit = false;
      requestDraw();
    },
    [requestDraw],
  );

  useImperativeHandle(
    ref,
    () => ({
      fit: () => {
        view.current.fit = true;
        requestDraw();
      },
      actual: () => zoomTo(1),
      zoomBy: (factor: number) => {
        // Step through 100% exactly rather than jumping over it.
        const s = view.current.scale;
        const next = s * factor;
        zoomTo((s < 1 && next > 1) || (s > 1 && next < 1) ? 1 : next);
      },
    }),
    [requestDraw, zoomTo],
  );

  const toCanvas = (clientX: number, clientY: number): { x: number; y: number } => {
    const canvas = canvasRef.current;
    if (!canvas) return { x: 0, y: 0 };
    const r = canvas.getBoundingClientRect();
    return {
      x: (clientX - r.left) * (canvas.width / Math.max(1, r.width)),
      y: (clientY - r.top) * (canvas.height / Math.max(1, r.height)),
    };
  };

  const toImage = (clientX: number, clientY: number): { x: number; y: number } => {
    const p = toCanvas(clientX, clientY);
    const v = view.current;
    return { x: (p.x - Math.round(v.tx)) / v.scale, y: (p.y - Math.round(v.ty)) / v.scale };
  };

  // Wheel must be a non-passive native listener to be able to preventDefault.
  useEffect(() => {
    const el = wrapRef.current;
    if (!el) return;
    const onWheel = (e: WheelEvent) => {
      if (!imageSize()) return;
      e.preventDefault();
      const unit = e.deltaMode === 1 ? 33 : 1; // lines -> approx pixels
      const factor = Math.exp(-e.deltaY * unit * 0.0015);
      const p = toCanvas(e.clientX, e.clientY);
      zoomTo(view.current.scale * factor, p.x, p.y);
    };
    el.addEventListener("wheel", onWheel, { passive: false });
    return () => el.removeEventListener("wheel", onWheel);
  }, [zoomTo]);

  // Space temporarily turns the brush into the pan hand.
  useEffect(() => {
    const down = (e: KeyboardEvent) => {
      if (e.code === "Space" && !isTypingTarget(e.target)) spaceHeld.current = true;
    };
    const up = (e: KeyboardEvent) => {
      if (e.code === "Space") spaceHeld.current = false;
    };
    const blur = () => {
      spaceHeld.current = false;
    };
    window.addEventListener("keydown", down);
    window.addEventListener("keyup", up);
    window.addEventListener("blur", blur);
    return () => {
      window.removeEventListener("keydown", down);
      window.removeEventListener("keyup", up);
      window.removeEventListener("blur", blur);
    };
  }, []);

  const moveBrushCursor = (e: ReactPointerEvent<HTMLDivElement>) => {
    const el = cursorRef.current;
    const wrap = wrapRef.current;
    if (!el || !wrap) return;
    if (!brush) {
      el.style.display = "none";
      return;
    }
    const r = wrap.getBoundingClientRect();
    const d = (brush.size * view.current.scale) / (window.devicePixelRatio || 1);
    el.style.display = "block";
    el.style.width = `${d}px`;
    el.style.height = `${d}px`;
    el.style.left = `${e.clientX - r.left - d / 2}px`;
    el.style.top = `${e.clientY - r.top - d / 2}px`;
  };

  const onPointerDown = (e: ReactPointerEvent<HTMLDivElement>) => {
    if (!imageSize()) return;
    const wantsPan = e.button === 1 || (e.button === 0 && (!brush || spaceHeld.current));
    if (wantsPan) {
      e.preventDefault();
      e.currentTarget.setPointerCapture(e.pointerId);
      drag.current = { kind: "pan", x: e.clientX, y: e.clientY };
      setPanning(true);
    } else if (e.button === 0 && brush && mask) {
      e.preventDefault();
      e.currentTarget.setPointerCapture(e.pointerId);
      const p = toImage(e.clientX, e.clientY);
      paintSegment(mask, p.x, p.y, p.x, p.y, brush.size, brush.erase);
      drag.current = { kind: "paint", x: p.x, y: p.y };
      requestDraw();
    }
  };

  const onPointerMove = (e: ReactPointerEvent<HTMLDivElement>) => {
    moveBrushCursor(e);
    const d = drag.current;
    if (!d) return;
    if (d.kind === "pan") {
      const k = window.devicePixelRatio || 1;
      const v = view.current;
      v.tx += (e.clientX - d.x) * k;
      v.ty += (e.clientY - d.y) * k;
      // Panning a fitted image is a no-op (constrain() re-centres it), so stay in "fit".
      const canvas = canvasRef.current;
      const size = imageSize();
      if (canvas && size && (size.iw * v.scale > canvas.width || size.ih * v.scale > canvas.height)) {
        v.fit = false;
      }
      d.x = e.clientX;
      d.y = e.clientY;
      requestDraw();
    } else if (brush && mask) {
      const p = toImage(e.clientX, e.clientY);
      paintSegment(mask, d.x, d.y, p.x, p.y, brush.size, brush.erase);
      d.x = p.x;
      d.y = p.y;
      requestDraw();
    }
  };

  const endDrag = (e: ReactPointerEvent<HTMLDivElement>) => {
    const d = drag.current;
    if (!d) return;
    drag.current = null;
    if (e.currentTarget.hasPointerCapture(e.pointerId)) e.currentTarget.releasePointerCapture(e.pointerId);
    if (d.kind === "pan") setPanning(false);
    else live.current.onMaskPainted();
  };

  const onDoubleClick = (e: React.MouseEvent<HTMLDivElement>) => {
    if (brush || !imageSize()) return;
    if (view.current.fit) {
      const p = toCanvas(e.clientX, e.clientY);
      zoomTo(1, p.x, p.y);
    } else {
      view.current.fit = true;
      requestDraw();
    }
  };

  // --- split divider -------------------------------------------------------
  const dividerDrag = useRef(false);
  const setSplitFromClient = (clientX: number) => {
    const wrap = wrapRef.current;
    if (!wrap) return;
    const r = wrap.getBoundingClientRect();
    setSplitFrac(clamp((clientX - r.left) / Math.max(1, r.width), 0.02, 0.98));
  };
  const onDividerDown = (e: ReactPointerEvent<HTMLDivElement>) => {
    e.stopPropagation();
    e.preventDefault();
    e.currentTarget.setPointerCapture(e.pointerId);
    e.currentTarget.focus();
    dividerDrag.current = true;
  };
  const onDividerMove = (e: ReactPointerEvent<HTMLDivElement>) => {
    if (dividerDrag.current) setSplitFromClient(e.clientX);
  };
  const onDividerUp = (e: ReactPointerEvent<HTMLDivElement>) => {
    dividerDrag.current = false;
    if (e.currentTarget.hasPointerCapture(e.pointerId)) e.currentTarget.releasePointerCapture(e.pointerId);
  };
  const onDividerKey = (e: ReactKeyboardEvent<HTMLDivElement>) => {
    const step = e.shiftKey ? 0.1 : 0.02;
    if (e.key === "ArrowLeft") setSplitFrac((f) => clamp(f - step, 0.02, 0.98));
    else if (e.key === "ArrowRight") setSplitFrac((f) => clamp(f + step, 0.02, 0.98));
    else if (e.key === "Home") setSplitFrac(0.02);
    else if (e.key === "End") setSplitFrac(0.98);
    else return;
    e.preventDefault();
  };

  const showSplit = split && !showOriginal && original !== null;
  const cls = ["viewer", brush ? "viewer--brush" : "", panning ? "viewer--panning" : ""].filter(Boolean).join(" ");

  return (
    <div
      ref={wrapRef}
      className={cls}
      onPointerDown={onPointerDown}
      onPointerMove={onPointerMove}
      onPointerUp={endDrag}
      onPointerCancel={endDrag}
      onPointerLeave={() => {
        if (cursorRef.current) cursorRef.current.style.display = "none";
      }}
      onDoubleClick={onDoubleClick}
      onAuxClick={(e) => e.preventDefault()}
    >
      <canvas ref={canvasRef} className="viewer__canvas" aria-label="Ảnh xem trước" role="img" />
      <div ref={cursorRef} className={`viewer__brush-cursor${brush?.erase ? " viewer__brush-cursor--erase" : ""}`} aria-hidden="true" />

      {showSplit && (
        <>
          <span className="viewer__tag viewer__tag--left">Trước</span>
          <span className="viewer__tag viewer__tag--right">Sau</span>
          <div
            className="viewer__divider"
            style={{ left: `${splitFrac * 100}%` }}
            role="separator"
            aria-orientation="vertical"
            aria-label="Vạch chia Trước / Sau"
            aria-valuemin={2}
            aria-valuemax={98}
            aria-valuenow={Math.round(splitFrac * 100)}
            tabIndex={0}
            onPointerDown={onDividerDown}
            onPointerMove={onDividerMove}
            onPointerUp={onDividerUp}
            onPointerCancel={onDividerUp}
            onKeyDown={onDividerKey}
            onDoubleClick={(e) => {
              e.stopPropagation();
              setSplitFrac(0.5);
            }}
          >
            <span className="viewer__divider-grip" aria-hidden="true" />
          </div>
        </>
      )}
      {showOriginal && <span className="viewer__tag viewer__tag--left viewer__tag--strong">Trước (ảnh gốc)</span>}

      {busy && (
        <div className="viewer__busy" role="status">
          <span className="spinner" aria-hidden="true" />
          Đang dựng xem trước…
        </div>
      )}
      {showProxyNote && (
        <div className="viewer__note">
          Xem trước ở độ phân giải thấp hơn ảnh gốc; ảnh xuất dùng độ phân giải đầy đủ
        </div>
      )}
      {brush && (
        <div className="viewer__note viewer__note--top">
          Tô lên vùng được phép thay đổi. Giữ phím cách hoặc nút chuột giữa để kéo ảnh.
        </div>
      )}
    </div>
  );
});
