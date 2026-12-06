import {
  Columns2,
  Download,
  Eye,
  FileDown,
  FileUp,
  FolderOpen,
  Maximize,
  Redo2,
  Settings,
  Undo2,
  ZoomIn,
  ZoomOut,
} from "lucide-react";
import type { ZoomInfo } from "./Viewer";

type Props = {
  hasDoc: boolean;
  fileName: string | null;
  opening: boolean;
  canUndo: boolean;
  canRedo: boolean;
  split: boolean;
  holding: boolean;
  zoom: ZoomInfo;
  tier: string | null;
  tierLabel: string | null;
  onOpen: () => void;
  onExport: () => void;
  onUndo: () => void;
  onRedo: () => void;
  onHold: (down: boolean) => void;
  onToggleSplit: () => void;
  onZoomIn: () => void;
  onZoomOut: () => void;
  onZoomFit: () => void;
  onZoomActual: () => void;
  onSaveRecipe: () => void;
  onLoadRecipe: () => void;
  onSettings: () => void;
};

export function TopBar(p: Props) {
  const off = !p.hasDoc;
  return (
    <header className="topbar">
      <div className="topbar__brand" aria-label="Pixelift">
        <svg width="18" height="18" viewBox="0 0 32 32" aria-hidden="true">
          <rect width="32" height="32" rx="6" fill="#3a3a3a" />
          <path d="M6 23l7-9 5 6 3-4 5 7z" fill="#d8d8d8" />
          <circle cx="22" cy="10" r="2.5" fill="#e0a13a" />
        </svg>
        <span>Pixelift</span>
      </div>

      <div className="topbar__group">
        <button type="button" className="btn" onClick={p.onOpen} disabled={p.opening} title="Mở ảnh (Ctrl+O)">
          <FolderOpen size={15} aria-hidden="true" />
          Mở ảnh
        </button>
        <button type="button" className="btn btn--primary" onClick={p.onExport} disabled={off} title="Xuất ảnh (Ctrl+E)">
          <Download size={15} aria-hidden="true" />
          Xuất
        </button>
      </div>

      <div className="topbar__group" role="group" aria-label="Lịch sử điều chỉnh">
        <button type="button" className="icon-btn" onClick={p.onUndo} disabled={off || !p.canUndo} aria-label="Hoàn tác" title="Hoàn tác điều chỉnh (Ctrl+Z)">
          <Undo2 size={16} aria-hidden="true" />
        </button>
        <button type="button" className="icon-btn" onClick={p.onRedo} disabled={off || !p.canRedo} aria-label="Làm lại" title="Làm lại điều chỉnh (Ctrl+Y)">
          <Redo2 size={16} aria-hidden="true" />
        </button>
      </div>

      <div className="topbar__group" role="group" aria-label="So sánh trước và sau">
        <button
          type="button"
          className={`btn btn--ghost${p.holding ? " is-active" : ""}`}
          disabled={off}
          aria-pressed={p.holding}
          title="Giữ để xem ảnh gốc (phím \)"
          onPointerDown={(e) => {
            if (e.button !== 0) return;
            e.currentTarget.setPointerCapture(e.pointerId);
            p.onHold(true);
          }}
          onPointerUp={() => p.onHold(false)}
          onPointerCancel={() => p.onHold(false)}
          onLostPointerCapture={() => p.onHold(false)}
          onKeyDown={(e) => {
            if ((e.key === " " || e.key === "Enter") && !e.repeat) p.onHold(true);
          }}
          onKeyUp={(e) => {
            if (e.key === " " || e.key === "Enter") p.onHold(false);
          }}
          onBlur={() => p.onHold(false)}
        >
          <Eye size={15} aria-hidden="true" />
          Giữ xem gốc
        </button>
        <button
          type="button"
          className={`btn btn--ghost${p.split ? " is-active" : ""}`}
          disabled={off}
          aria-pressed={p.split}
          onClick={p.onToggleSplit}
          title="Chia đôi màn hình: Trước | Sau"
        >
          <Columns2 size={15} aria-hidden="true" />
          Chia đôi
        </button>
      </div>

      <div className="topbar__group" role="group" aria-label="Thu phóng">
        <button type="button" className="icon-btn" onClick={p.onZoomOut} disabled={off} aria-label="Thu nhỏ" title="Thu nhỏ">
          <ZoomOut size={16} aria-hidden="true" />
        </button>
        <span className="topbar__zoom" aria-live="off" title="Tỉ lệ so với điểm ảnh của bản xem trước">
          {p.hasDoc ? `${p.zoom.percent}%` : "—"}
        </span>
        <button type="button" className="icon-btn" onClick={p.onZoomIn} disabled={off} aria-label="Phóng to" title="Phóng to">
          <ZoomIn size={16} aria-hidden="true" />
        </button>
        <button
          type="button"
          className={`btn btn--ghost btn--tight${p.hasDoc && p.zoom.fit ? " is-active" : ""}`}
          onClick={p.onZoomFit}
          disabled={off}
          aria-pressed={p.hasDoc && p.zoom.fit}
          title="Vừa khung (Ctrl+0)"
        >
          <Maximize size={14} aria-hidden="true" />
          Vừa
        </button>
        <button
          type="button"
          className={`btn btn--ghost btn--tight${p.hasDoc && !p.zoom.fit && p.zoom.percent === 100 ? " is-active" : ""}`}
          onClick={p.onZoomActual}
          disabled={off}
          title="100%: một điểm ảnh xem trước bằng một điểm ảnh màn hình (Ctrl+1)"
        >
          100%
        </button>
      </div>

      <div className="topbar__spacer">
        {p.fileName && (
          <span className="topbar__file" title={p.fileName}>
            {p.fileName}
          </span>
        )}
      </div>

      <div className="topbar__group">
        <button type="button" className="icon-btn" onClick={p.onSaveRecipe} disabled={off} aria-label="Lưu công thức" title="Lưu công thức">
          <FileDown size={16} aria-hidden="true" />
        </button>
        <button type="button" className="icon-btn" onClick={p.onLoadRecipe} disabled={off} aria-label="Mở công thức" title="Mở công thức">
          <FileUp size={16} aria-hidden="true" />
        </button>
        {p.tier && (
          <span className="badge" title={p.tierLabel ?? undefined}>
            {p.tier}
          </span>
        )}
        <button type="button" className="icon-btn" onClick={p.onSettings} aria-label="Cài đặt" title="Cài đặt">
          <Settings size={16} aria-hidden="true" />
        </button>
      </div>
    </header>
  );
}
