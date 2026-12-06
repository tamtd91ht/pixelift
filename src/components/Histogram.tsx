import { useEffect, useMemo, useRef } from "react";
import { computeHistogram } from "../lib/histogram";
import type { PreviewImage } from "../lib/types";

type Props = { image: PreviewImage | null };

const CLIP_THRESHOLD_PCT = 0.1;
const HEIGHT_CSS = 84;

function fmtPct(p: number): string {
  return p < 0.1 ? "<0,1" : p.toFixed(1).replace(".", ",");
}

/** Luminance + RGB histogram of whatever the viewer is currently showing. */
export function Histogram({ image }: Props) {
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const hist = useMemo(() => (image ? computeHistogram(image) : null), [image]);

  useEffect(() => {
    const canvas = canvasRef.current;
    if (!canvas) return;
    const dpr = window.devicePixelRatio || 1;
    const w = Math.max(1, Math.round(canvas.clientWidth * dpr));
    const h = Math.max(1, Math.round(HEIGHT_CSS * dpr));
    if (canvas.width !== w || canvas.height !== h) {
      canvas.width = w;
      canvas.height = h;
    }
    const ctx = canvas.getContext("2d");
    if (!ctx) return;
    ctx.clearRect(0, 0, w, h);
    if (!hist) return;

    // Square-root scale keeps small but meaningful populations visible.
    const peak = Math.sqrt(hist.peak);
    const area = (bins: Uint32Array, fill: string | null, stroke: string | null) => {
      ctx.beginPath();
      ctx.moveTo(0, h);
      for (let i = 0; i < 256; i++) {
        const x = (i / 255) * w;
        const y = h - Math.min(1, Math.sqrt(bins[i]) / peak) * (h - 2);
        ctx.lineTo(x, y);
      }
      ctx.lineTo(w, h);
      ctx.closePath();
      if (fill) {
        ctx.fillStyle = fill;
        ctx.fill();
      }
      if (stroke) {
        ctx.strokeStyle = stroke;
        ctx.lineWidth = dpr;
        ctx.stroke();
      }
    };
    // Additive blending: overlaps of R, G and B read as yellow/cyan/magenta/white.
    ctx.globalCompositeOperation = "lighter";
    area(hist.r, "rgba(214, 72, 72, 0.6)", null);
    area(hist.g, "rgba(72, 170, 84, 0.6)", null);
    area(hist.b, "rgba(70, 110, 220, 0.6)", null);
    ctx.globalCompositeOperation = "source-over";
    area(hist.l, null, "rgba(235, 235, 235, 0.85)");
  }, [hist]);

  const lo = hist ? hist.clipShadowsPct : 0;
  const hi = hist ? hist.clipHighlightsPct : 0;
  const loOn = lo >= CLIP_THRESHOLD_PCT;
  const hiOn = hi >= CLIP_THRESHOLD_PCT;

  return (
    <div className="histogram">
      <div className="histogram__plot">
        <canvas
          ref={canvasRef}
          className="histogram__canvas"
          role="img"
          aria-label="Biểu đồ phân bố độ sáng và ba kênh màu của ảnh đang hiển thị"
        />
        <span
          className={`histogram__clip histogram__clip--lo${loOn ? " is-on" : ""}`}
          title={loOn ? `Vùng tối bị cắt: ${fmtPct(lo)}% điểm ảnh chạm mức 0` : "Vùng tối không bị cắt"}
        />
        <span
          className={`histogram__clip histogram__clip--hi${hiOn ? " is-on" : ""}`}
          title={hiOn ? `Vùng sáng bị cắt: ${fmtPct(hi)}% điểm ảnh chạm mức 255` : "Vùng sáng không bị cắt"}
        />
      </div>
      <div className="histogram__legend">
        <span className={loOn ? "is-warn" : ""}>Cắt tối {fmtPct(lo)}%</span>
        <span className={hiOn ? "is-warn" : ""}>Cắt sáng {fmtPct(hi)}%</span>
      </div>
    </div>
  );
}
