import { useState } from "react";
import { Brush, Download, Eraser, ImagePlus, Scissors, Sparkles, Trash2, Undo2, Wand2, X } from "lucide-react";
import { useElapsed } from "../hooks/useElapsed";
import { formatInt, formatMegapixels, splitPath } from "../lib/format";
import { formatParam, GROUP_LABELS, isStepActive } from "../lib/recipe";
import type { AiSettings, AssistantResult, DocInfo, OpSpec, Placement, PlanInfo, PreviewImage, Recipe } from "../lib/types";
import { LayerControls } from "./LayerControls";
import { Histogram } from "./Histogram";
import { Slider } from "./Slider";

const EXAMPLES = [
  "Làm ảnh sáng và trong hơn",
  "Ghép người ở ảnh tham chiếu vào bên trái",
  "Xoá người đứng phía sau",
  "Làm mờ hậu cảnh",
  "Tách nền trong suốt",
];

const MAX_REFERENCES = 3;

/** EXIF keys worth showing, in order, with the names different extractors use. */
const EXIF_FIELDS: Array<{ label: string; keys: string[] }> = [
  { label: "Máy ảnh", keys: ["Model", "CameraModel", "camera"] },
  { label: "Ống kính", keys: ["LensModel", "Lens", "lens"] },
  { label: "Tiêu cự", keys: ["FocalLength", "focal_length"] },
  { label: "Khẩu độ", keys: ["FNumber", "ApertureValue", "aperture"] },
  { label: "Tốc độ", keys: ["ExposureTime", "ShutterSpeedValue", "shutter"] },
  { label: "ISO", keys: ["ISO", "ISOSpeedRatings", "PhotographicSensitivity", "iso"] },
  { label: "Ngày chụp", keys: ["DateTimeOriginal", "DateTime", "date"] },
];

function pickExif(exif: Record<string, string>): Array<{ label: string; value: string }> {
  const lower = new Map(Object.entries(exif).map(([k, v]) => [k.toLowerCase(), v]));
  const rows: Array<{ label: string; value: string }> = [];
  for (const f of EXIF_FIELDS) {
    for (const k of f.keys) {
      const v = lower.get(k.toLowerCase());
      if (v !== undefined && v !== "") {
        rows.push({ label: f.label, value: v });
        break;
      }
    }
  }
  // Unknown key naming: still show something rather than nothing.
  if (rows.length === 0) {
    for (const [k, v] of Object.entries(exif).slice(0, 5)) rows.push({ label: k, value: v });
  }
  return rows;
}

export type AssistantOutcome = Pick<
  AssistantResult,
  "kind" | "message" | "provider" | "model" | "changed_area_pct" | "needs_models" | "device"
>;

type Props = {
  info: DocInfo;
  schema: OpSpec[];
  recipe: Recipe;
  displayed: PreviewImage | null;
  ai: AiSettings | null;
  /** Local switch from Settings: when false nothing may be uploaded. */
  uploadAllowed: boolean;
  assistantBusy: boolean;
  autoBusy: boolean;
  aiUndoBusy: boolean;
  outcome: AssistantOutcome | null;
  /** What the assistant is doing right now (from the backend), while busy. */
  stage: string | null;
  /** The subject inserted last, while it can still be moved. */
  layer: Placement | null;
  layerBusy: boolean;
  removeBusy: boolean;
  plan: PlanInfo | null;
  brushOn: boolean;
  brushSize: number;
  brushErase: boolean;
  maskPct: number;
  onBrushOn: (on: boolean) => void;
  onBrushSize: (size: number) => void;
  onBrushErase: (erase: boolean) => void;
  onClearMask: () => void;
  onPlaceLayer: (placement: Placement) => void;
  onRemovePainted: () => void;
  onRun: (instruction: string, referencePaths: string[]) => void;
  onAuto: () => void;
  onAiUndo: () => void;
  onPickReference: () => Promise<string | null>;
  onOpenSettings: () => void;
};

export function AssistantPanel(p: Props) {
  const { info, ai } = p;
  const [instruction, setInstruction] = useState("");
  const [references, setReferences] = useState<string[]>([]);
  const [picking, setPicking] = useState(false);
  const elapsed = useElapsed(p.assistantBusy);

  const provider = ai ? ai.providers.find((x) => x.id === ai.image_provider) ?? null : null;
  const claudeReady = !!ai && ai.claude.key_set;
  const imageReady = !!provider && provider.key_set;
  const anyKey = claudeReady || imageReady;

  // Who receives the preview, derived from which keys exist.
  const services: string[] = [];
  if (claudeReady) services.push("Anthropic (Claude)");
  if (imageReady && provider) services.push(provider.label);

  let blocked: string | null = null;
  if (!ai) blocked = "Chưa đọc được cấu hình AI.";
  else if (!p.uploadAllowed) blocked = "Bạn đã tắt việc gửi ảnh ra ngoài máy trong Cài đặt.";
  else if (!anyKey) blocked = "Cần khoá API của Claude hoặc của model sinh ảnh để dùng trợ lý.";

  const busy = p.assistantBusy || p.autoBusy || p.aiUndoBusy || p.layerBusy || p.removeBusy;
  const canRun = !blocked && !busy && instruction.trim() !== "";
  const elapsedRemove = useElapsed(p.removeBusy);
  // Inserting needs the photo the subject comes from.
  const wantsInsert = /ghép|chèn|thêm (người|vật)|đưa .* vào|ảnh (2|hai|tham chiếu)/i.test(instruction);
  const needsReference = wantsInsert && references.length === 0;

  const addReference = async () => {
    if (picking || references.length >= MAX_REFERENCES) return;
    setPicking(true);
    try {
      const path = await p.onPickReference();
      if (path) setReferences((list) => (list.includes(path) || list.length >= MAX_REFERENCES ? list : [...list, path]));
    } finally {
      setPicking(false);
    }
  };

  const planSteps = p.schema
    .map((spec, i) => ({ spec, step: p.recipe.steps[i] }))
    .filter((x) => x.step !== undefined && isStepActive(x.spec, x.step));

  // After undo (or a full reset) no step carries a reason any more: the plan text no longer describes the recipe.
  const plan = p.plan && p.recipe.steps.some((s) => !!s.why) ? p.plan : null;

  const exifRows = pickExif(info.exif);

  return (
    <aside className="panel panel--left" aria-label="Trợ lý và thông tin ảnh">
      <div className="panel__scroll">
        <section className="assistant" aria-labelledby="assistant-title">
          <h2 className="panel__title" id="assistant-title">
            <Sparkles size={15} aria-hidden="true" />
            Trợ lý chỉnh ảnh
          </h2>

          <label className="field-label" htmlFor="assistant-instruction">
            Bạn muốn làm gì với ảnh này?
          </label>
          <textarea
            id="assistant-instruction"
            className="textarea"
            rows={3}
            value={instruction}
            placeholder="Ví dụ: làm ảnh tươi hơn nhưng vẫn tự nhiên"
            disabled={p.assistantBusy}
            onChange={(e) => setInstruction(e.currentTarget.value)}
            onKeyDown={(e) => {
              if (e.key === "Enter" && (e.ctrlKey || e.metaKey) && canRun) {
                e.preventDefault();
                p.onRun(instruction.trim(), references);
              }
            }}
          />
          <div className="chips" aria-label="Gợi ý">
            {EXAMPLES.map((ex) => (
              <button key={ex} type="button" className="chip" disabled={p.assistantBusy} onClick={() => setInstruction(ex)}>
                {ex}
              </button>
            ))}
          </div>

          <div className="subsection">
            <div className="subsection__head">
              <h3 className="subsection__title">Ảnh tham chiếu</h3>
              <button
                type="button"
                className="btn btn--ghost btn--small"
                onClick={() => void addReference()}
                disabled={picking || p.assistantBusy || references.length >= MAX_REFERENCES}
              >
                <ImagePlus size={13} aria-hidden="true" />
                Thêm
              </button>
            </div>
            {needsReference ? (
              <p className="small hint-warn" role="status">
                Để ghép, hãy bấm “Thêm” và chọn ảnh có người hoặc vật cần ghép. Không có ảnh này, việc ghép phải nhờ model
                sinh ảnh trực tuyến (cần khoá).
              </p>
            ) : references.length === 0 ? (
              <p className="muted small">Ví dụ: ảnh người cần ghép vào. Tối đa {MAX_REFERENCES} ảnh.</p>
            ) : (
              <ul className="reflist">
                {references.map((path) => (
                  <li key={path} className="reflist__item">
                    <span className="reflist__name" title={path}>
                      {splitPath(path).name}
                    </span>
                    <button
                      type="button"
                      className="icon-btn icon-btn--small"
                      aria-label={`Bỏ ảnh tham chiếu ${splitPath(path).name}`}
                      title="Bỏ ảnh này"
                      disabled={p.assistantBusy}
                      onClick={() => setReferences((list) => list.filter((x) => x !== path))}
                    >
                      <X size={13} aria-hidden="true" />
                    </button>
                  </li>
                ))}
              </ul>
            )}
          </div>

          <div className="subsection">
            <div className="subsection__head">
              <h3 className="subsection__title">Vùng được phép thay đổi</h3>
              <button
                type="button"
                className={`btn btn--ghost btn--small${p.brushOn ? " is-active" : ""}`}
                aria-pressed={p.brushOn}
                onClick={() => p.onBrushOn(!p.brushOn)}
                disabled={p.assistantBusy}
                title="Bật cọ rồi tô lên ảnh để giới hạn vùng AI được vẽ lại"
              >
                <Brush size={13} aria-hidden="true" />
                {p.brushOn ? "Đang tô" : "Tô vùng"}
              </button>
            </div>
            <p className="muted small">
              {p.maskPct > 0
                ? `Đã tô khoảng ${p.maskPct < 1 ? "<1" : Math.round(p.maskPct)}% khung hình. Phần còn lại sẽ được giữ nguyên.`
                : "Không bắt buộc. Tô lên vật cần xoá, hoặc vùng AI được phép vẽ lại."}
            </p>
            {(p.brushOn || p.maskPct > 0) && (
              <div className="brushbar">
                {p.brushOn && (
                  <>
                    <label className="brushbar__label" htmlFor="brush-size">
                      Cỡ cọ
                    </label>
                    <Slider
                      id="brush-size"
                      compact
                      min={5}
                      max={300}
                      step={1}
                      value={p.brushSize}
                      onInput={p.onBrushSize}
                      onCommit={() => undefined}
                    />
                    <span className="brushbar__value">{p.brushSize}px</span>
                    <button
                      type="button"
                      className={`icon-btn icon-btn--small${p.brushErase ? " is-active" : ""}`}
                      aria-pressed={p.brushErase}
                      aria-label="Chế độ tẩy"
                      title="Tẩy: xoá bớt vùng đã tô"
                      onClick={() => p.onBrushErase(!p.brushErase)}
                    >
                      <Eraser size={14} aria-hidden="true" />
                    </button>
                  </>
                )}
                <button
                  type="button"
                  className="icon-btn icon-btn--small brushbar__clear"
                  aria-label="Xoá toàn bộ vùng đã tô"
                  title="Xoá toàn bộ vùng đã tô"
                  disabled={p.maskPct === 0 || p.assistantBusy}
                  onClick={p.onClearMask}
                >
                  <Trash2 size={14} aria-hidden="true" />
                </button>
              </div>
            )}
            {p.maskPct > 0 && (
              <button
                type="button"
                className="btn btn--small"
                disabled={busy}
                onClick={p.onRemovePainted}
                title="Xoá vật trong vùng đã tô và dựng lại nền bằng model trên máy, không gửi ảnh đi đâu"
              >
                {p.removeBusy ? <span className="spinner" aria-hidden="true" /> : <Scissors size={13} aria-hidden="true" />}
                {p.removeBusy ? `Đang xoá… ${elapsedRemove} giây` : "Xoá vùng đã tô (trên máy)"}
              </button>
            )}
          </div>

          <button
            type="button"
            className="btn btn--primary btn--block btn--large"
            disabled={!canRun}
            onClick={() => p.onRun(instruction.trim(), references)}
            title="Ctrl+Enter"
          >
            {p.assistantBusy ? <span className="spinner" aria-hidden="true" /> : <Wand2 size={16} aria-hidden="true" />}
            {p.assistantBusy ? `Đang thực hiện… ${elapsed} giây` : "Thực hiện"}
          </button>
          {(p.assistantBusy || p.removeBusy) && (
            <p className="muted small stage-line" role="status">
              {p.stage ?? "Chỉnh tông màu thường mất 10–40 giây; xoá, ghép hoặc đổi nền chạy trên máy mất thêm khoảng một phút."}
            </p>
          )}

          {blocked && !claudeReady && p.maskPct > 0 && (
            <p className="muted small">Không cần Claude: “Xoá vùng đã tô” chạy hoàn toàn trên máy.</p>
          )}
          {blocked ? (
            <div className="notice">
              <p>{blocked}</p>
              <button type="button" className="btn btn--small" onClick={p.onOpenSettings}>
                Mở Cài đặt
              </button>
            </div>
          ) : (
            !p.assistantBusy && (
              <p className="muted small privacy">
                Khi bấm “Thực hiện”, bản thu nhỏ của ảnh
                {references.length > 0 ? " và các ảnh tham chiếu" : ""} sẽ được gửi tới: <strong>{services.join(", ")}</strong>.
                {!claudeReady && " Chưa cài Claude Code nên trợ lý không thể lập kế hoạch."}
                {claudeReady && " Xoá vật, ghép người và đổi nền chạy bằng model trên máy."}
                {!imageReady && " Chưa có khoá model sinh ảnh nên chưa thể vẽ thêm nội dung mới (ví dụ thêm một vật không có trong ảnh nào)."}
              </p>
            )
          )}

          <button type="button" className="btn btn--block" onClick={p.onAuto} disabled={busy}>
            {p.autoBusy && <span className="spinner" aria-hidden="true" />}
            Tự động nâng cấp (không cần mạng)
          </button>
        </section>

        {(p.outcome || p.layer || info.revision > 0) && (
          <section className="section" aria-label="Kết quả trợ lý">
            <h3 className="section__title">Trợ lý trả lời</h3>
            {p.outcome && (
              <>
                <p className="outcome">{p.outcome.message}</p>
                {p.outcome.needs_models.length > 0 && (
                  <div className="notice">
                    <p>Việc này cần tải model chạy trên máy (một lần, tổng khoảng 250 MB). Ảnh không rời khỏi máy khi chạy model.</p>
                    <button type="button" className="btn btn--small" onClick={p.onOpenSettings}>
                      <Download size={13} aria-hidden="true" />
                      Tải model trong Cài đặt
                    </button>
                  </div>
                )}
                {p.outcome.device && <p className="muted small">Model chạy trên máy ({p.outcome.device}); ảnh không được gửi đi để xử lý bước này.</p>}
                {(p.outcome.provider || p.outcome.changed_area_pct !== null) && (
                  <p className="muted small">
                    {p.outcome.provider && `Model sinh ảnh: ${p.outcome.provider}${p.outcome.model ? ` (${p.outcome.model})` : ""}. `}
                    {p.outcome.changed_area_pct !== null &&
                      `Đã vẽ lại khoảng ${p.outcome.changed_area_pct.toFixed(1).replace(".", ",")}% khung hình.`}
                  </p>
                )}
              </>
            )}
            {p.layer && (
              <LayerControls placement={p.layer} busy={p.layerBusy} disabled={busy && !p.layerBusy} onPlace={p.onPlaceLayer} />
            )}
            {info.revision > 0 && (
              <div className="notice notice--neutral">
                <p>
                  Ảnh nền đã qua {info.revision} lần chỉnh sửa bằng AI. Các lần này không nằm trong Hoàn tác/Làm lại của thanh
                  trượt; “Trước” vẫn là ảnh gốc.
                </p>
                <button type="button" className="btn btn--small" onClick={p.onAiUndo} disabled={busy}>
                  {p.aiUndoBusy ? <span className="spinner" aria-hidden="true" /> : <Undo2 size={13} aria-hidden="true" />}
                  Hoàn tác chỉnh sửa AI
                </button>
              </div>
            )}
          </section>
        )}

        {(plan || planSteps.length > 0) && (
          <section className="section" aria-label="Kế hoạch">
            <h3 className="section__title">
              Kế hoạch
              {plan && <span className="tag">{plan.source === "claude" ? "Claude" : "Tự động"}</span>}
            </h3>
            {plan && plan.summary && <p className="outcome">{plan.summary}</p>}
            {planSteps.length === 0 ? (
              <p className="muted small">Chưa có bước nào đang tác động lên ảnh.</p>
            ) : (
              <ol className="plan">
                {planSteps.map(({ spec, step }) => (
                  <li key={spec.op} className="plan__item">
                    <div className="plan__head">
                      <span className="plan__name">{spec.label}</span>
                      <span className="plan__values">
                        {spec.params
                          .filter((sp) => Math.abs((step.params[sp.name] ?? sp.default) - sp.default) > 1e-9)
                          .map((sp) => `${spec.params.length > 1 ? `${sp.label} ` : ""}${formatParam(sp, step.params[sp.name] ?? sp.default)}`)
                          .join(" · ")}
                        {step.strength < 1 ? ` · ${Math.round(step.strength * 100)}%` : ""}
                      </span>
                    </div>
                    {step.why ? (
                      <p className="plan__why">{step.why}</p>
                    ) : (
                      <p className="plan__why plan__why--manual">Chỉnh tay ({GROUP_LABELS[spec.group] ?? spec.group})</p>
                    )}
                  </li>
                ))}
              </ol>
            )}
            {plan && plan.cannot_fix.length > 0 && (
              <>
                <h4 className="section__subtitle">Không thể khắc phục</h4>
                <ul className="bullets bullets--warn">
                  {plan.cannot_fix.map((t, i) => (
                    <li key={i}>{t}</li>
                  ))}
                </ul>
              </>
            )}
          </section>
        )}

        <section className="section" aria-label="Chẩn đoán">
          <h3 className="section__title">Chẩn đoán</h3>
          {info.hints.length === 0 ? (
            <p className="muted small">Không có ghi nhận đặc biệt.</p>
          ) : (
            <ul className="bullets">
              {info.hints.map((h, i) => (
                <li key={i}>{h}</li>
              ))}
            </ul>
          )}
        </section>

        <section className="section" aria-label="Biểu đồ">
          <h3 className="section__title">Biểu đồ</h3>
          <Histogram image={p.displayed} />
        </section>

        <section className="section" aria-label="Thông tin ảnh">
          <h3 className="section__title">Thông tin ảnh</h3>
          <dl className="facts">
            <dt>Tệp</dt>
            <dd title={info.path}>{info.file_name}</dd>
            <dt>Kích thước</dt>
            <dd>
              {formatInt(info.width)} × {formatInt(info.height)} px · {formatMegapixels(info.megapixels)}
            </dd>
            <dt>Định dạng</dt>
            <dd>
              {info.format} · {info.bit_depth} bit{info.has_alpha ? " · có trong suốt" : ""}
            </dd>
            <dt>Hồ sơ màu</dt>
            <dd>{info.icc ?? "sRGB (mặc định)"}</dd>
            <dt>Xem trước</dt>
            <dd>
              {formatInt(info.preview_width)} × {formatInt(info.preview_height)} px
            </dd>
            {exifRows.map((r) => (
              <FactRow key={r.label} label={r.label} value={r.value} />
            ))}
          </dl>
        </section>
      </div>
    </aside>
  );
}

function FactRow({ label, value }: { label: string; value: string }) {
  return (
    <>
      <dt>{label}</dt>
      <dd title={value}>{value}</dd>
    </>
  );
}
