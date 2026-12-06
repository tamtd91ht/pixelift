import { useEffect, useRef, useState } from "react";
import { EXPORT_EXTENSIONS, type Backend } from "../lib/api";
import { errorMessage, fileStem, formatBytes, formatDuration, formatInt, splitPath } from "../lib/format";
import type { DocInfo, ExportFormat, ExportOptions, ExportProgress, ExportReport, Recipe } from "../lib/types";
import { Modal } from "./Modal";
import { Slider } from "./Slider";

type Props = {
  backend: Backend;
  info: DocInfo;
  recipe: Recipe;
  onClose: () => void;
};

type Phase =
  | { name: "idle" }
  | { name: "picking" }
  | { name: "exporting"; progress: ExportProgress | null }
  | { name: "done"; report: ExportReport }
  | { name: "error"; message: string };

const FORMATS: Array<{ id: ExportFormat; label: string; hint: string }> = [
  { id: "jpeg", label: "JPEG", hint: "Nhỏ gọn, phù hợp chia sẻ" },
  { id: "png", label: "PNG", hint: "Không mất dữ liệu, giữ trong suốt" },
  { id: "webp", label: "WebP", hint: "Nhỏ hơn JPEG, hợp cho web" },
];

const MAX_LONG_EDGE = 30000;

export function ExportDialog({ backend, info, recipe, onClose }: Props) {
  const [format, setFormat] = useState<ExportFormat>("jpeg");
  const [quality, setQuality] = useState(92);
  const [resize, setResize] = useState(false);
  const originalLong = Math.max(info.width, info.height);
  const [longEdgeText, setLongEdgeText] = useState(String(originalLong));
  const [keepMetadata, setKeepMetadata] = useState(true);
  const [phase, setPhase] = useState<Phase>({ name: "idle" });
  const alive = useRef(true);
  useEffect(() => {
    alive.current = true;
    return () => {
      alive.current = false;
    };
  }, []);

  const parsedLong = Number(longEdgeText);
  const longValid = Number.isInteger(parsedLong) && parsedLong >= 16 && parsedLong <= MAX_LONG_EDGE;
  const longEdge = resize && longValid ? parsedLong : null;
  const scale = longEdge ? longEdge / originalLong : 1;
  const outW = Math.max(1, Math.round(info.width * scale));
  const outH = Math.max(1, Math.round(info.height * scale));
  const enlarging = longEdge !== null && longEdge > originalLong;

  const working = phase.name === "picking" || phase.name === "exporting";
  const canExport = !working && (!resize || longValid);

  const run = async () => {
    if (!canExport) return;
    const options: ExportOptions = { format, quality, long_edge: longEdge, keep_metadata: keepMetadata };
    const { dir } = splitPath(info.path);
    const defaultPath = `${dir}${fileStem(info.file_name)}_pixelift.${EXPORT_EXTENSIONS[format]}`;
    setPhase({ name: "picking" });
    let unlisten: (() => void) | null = null;
    try {
      const path = await backend.pickExportPath(defaultPath, format);
      if (!alive.current) return;
      if (!path) {
        setPhase({ name: "idle" });
        return;
      }
      setPhase({ name: "exporting", progress: null });
      unlisten = await backend.onExportProgress((p) => {
        if (alive.current) setPhase((cur) => (cur.name === "exporting" ? { name: "exporting", progress: p } : cur));
      });
      const report = await backend.exportImage(recipe, path, options);
      if (alive.current) setPhase({ name: "done", report });
    } catch (e) {
      if (alive.current) setPhase({ name: "error", message: errorMessage(e) });
    } finally {
      if (unlisten) unlisten();
    }
  };

  const pct =
    phase.name === "exporting" && phase.progress && phase.progress.total > 0
      ? Math.min(100, Math.round((phase.progress.done / phase.progress.total) * 100))
      : null;

  return (
    <Modal
      title="Xuất ảnh"
      onClose={onClose}
      locked={phase.name === "exporting"}
      footer={
        <>
          <button type="button" className="btn" onClick={onClose} disabled={phase.name === "exporting"}>
            {phase.name === "done" ? "Đóng" : "Huỷ"}
          </button>
          <button type="button" className="btn btn--primary" onClick={() => void run()} disabled={!canExport} data-autofocus>
            {phase.name === "exporting" && <span className="spinner" aria-hidden="true" />}
            {phase.name === "done" ? "Xuất bản khác…" : "Chọn nơi lưu và xuất…"}
          </button>
        </>
      }
    >
      <fieldset className="form-block" disabled={working}>
        <legend className="form-legend">Định dạng</legend>
        <div className="segmented" role="radiogroup" aria-label="Định dạng">
          {FORMATS.map((f) => (
            <label key={f.id} className={`segmented__item${format === f.id ? " is-selected" : ""}`} title={f.hint}>
              <input type="radio" name="export-format" value={f.id} checked={format === f.id} onChange={() => setFormat(f.id)} />
              <span>{f.label}</span>
            </label>
          ))}
        </div>
        <p className="muted small">{FORMATS.find((f) => f.id === format)?.hint}</p>
      </fieldset>

      {format === "jpeg" && (
        <fieldset className="form-block" disabled={working}>
          <div className="form-row">
            <label htmlFor="export-quality">Chất lượng JPEG</label>
            <span className="form-value">{quality}</span>
          </div>
          <Slider
            id="export-quality"
            min={1}
            max={100}
            step={1}
            value={quality}
            onInput={setQuality}
            onCommit={() => undefined}
            onReset={() => setQuality(92)}
            title="Bấm đúp để về 92"
          />
          <p className="muted small">92 là mức cân bằng tốt giữa dung lượng và độ trung thực.</p>
        </fieldset>
      )}

      <fieldset className="form-block" disabled={working}>
        <legend className="form-legend">Kích thước</legend>
        <label className="check">
          <input type="checkbox" checked={resize} onChange={(e) => setResize(e.currentTarget.checked)} />
          <span>Đổi kích thước theo cạnh dài</span>
        </label>
        {resize && (
          <div className="form-row form-row--inline">
            <label htmlFor="export-long">Cạnh dài</label>
            <input
              id="export-long"
              className="input input--number"
              type="number"
              min={16}
              max={MAX_LONG_EDGE}
              step={1}
              value={longEdgeText}
              aria-invalid={!longValid}
              onChange={(e) => setLongEdgeText(e.currentTarget.value)}
            />
            <span className="muted">px</span>
          </div>
        )}
        {resize && !longValid ? (
          <p className="form-error small">Nhập số nguyên từ 16 đến {formatInt(MAX_LONG_EDGE)}.</p>
        ) : (
          <p className="small">
            Ảnh xuất: <strong>{formatInt(outW)} × {formatInt(outH)} px</strong>
            {!longEdge && " (kích thước gốc)"}
          </p>
        )}
        {enlarging && (
          <p className="muted small">
            Lớn hơn ảnh gốc ({formatInt(info.width)} × {formatInt(info.height)} px): phóng to không thể thêm chi tiết thật, chỉ
            làm ảnh to hơn.
          </p>
        )}
      </fieldset>

      <fieldset className="form-block" disabled={working}>
        <label className="check">
          <input type="checkbox" checked={keepMetadata} onChange={(e) => setKeepMetadata(e.currentTarget.checked)} />
          <span>Giữ siêu dữ liệu (EXIF, hồ sơ màu)</span>
        </label>
      </fieldset>

      <div className="export-status" aria-live="polite">
        {phase.name === "picking" && <p className="muted small">Đang chờ bạn chọn nơi lưu…</p>}
        {phase.name === "exporting" && (
          <>
            <progress className="progress" max={100} value={pct ?? undefined} aria-label="Tiến độ xuất ảnh" />
            <p className="muted small">{pct === null ? "Đang xuất ở độ phân giải đầy đủ…" : `Đang xuất… ${pct}%`}</p>
          </>
        )}
        {phase.name === "done" && (
          <div className="notice notice--success">
            <p>
              Đã xuất {formatInt(phase.report.width)} × {formatInt(phase.report.height)} px, {formatBytes(phase.report.bytes)}, trong{" "}
              {formatDuration(phase.report.millis)}.
            </p>
            <p className="path">{phase.report.path}</p>
          </div>
        )}
        {phase.name === "error" && (
          <div className="notice notice--error" role="alert">
            <p>Xuất ảnh không thành công: {phase.message}</p>
          </div>
        )}
      </div>
    </Modal>
  );
}
