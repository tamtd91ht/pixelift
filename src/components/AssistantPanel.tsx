import { useEffect, useRef, useState } from "react";
import {
  Brush,
  Download,
  Eraser,
  ImagePlus,
  KeyRound,
  MessageSquareReply,
  Paperclip,
  RotateCcw,
  Scissors,
  SendHorizontal,
  Sparkles,
  Trash2,
  Undo2,
  X,
} from "lucide-react";
import { useElapsed } from "../hooks/useElapsed";
import { formatInt, formatMegapixels, splitPath } from "../lib/format";
import { formatParam, GROUP_LABELS, isStepActive } from "../lib/recipe";
import type {
  AiSettings,
  AssistantAsk,
  AssistantResult,
  DocInfo,
  OpSpec,
  Placement,
  PlanInfo,
  PreviewImage,
  Recipe,
} from "../lib/types";
import { BlurControls } from "./BlurControls";
import { LayerControls } from "./LayerControls";
import { Histogram } from "./Histogram";
import { Slider } from "./Slider";

const EXAMPLES = [
  "Làm ảnh sáng và trong hơn",
  "Ghép người ở ảnh mẫu vào bên trái",
  "Xoá người đứng phía sau",
  "Làm mờ hậu cảnh",
  "Thay nền bằng nền của ảnh mẫu",
  "Tách nền trong suốt",
];

const MAX_REFERENCES = 3;

/** What the composer sends when the user answered a request without typing anything. */
const SENT_PHOTO = "Đây là ảnh tôi muốn dùng.";
const SENT_MASK = "Tôi đã tô vùng trên ảnh.";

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

/** One message of the conversation about the open photo. */
export type ChatTurn = {
  id: number;
  /** "note" is something the app did (an undo), shown but not sent to Claude. */
  role: "user" | "assistant" | "note";
  text: string;
  /** User: the photos attached to this message (full paths). */
  refs?: string[];
  /** User: a painted area went with this message. */
  masked?: boolean;
  /** User: the painted-area removal, which runs without Claude. */
  local?: boolean;
  /** Assistant: the request failed; `text` is the error. */
  error?: boolean;
  asks?: AssistantAsk[];
  kind?: AssistantResult["kind"];
  provider?: string | null;
  model?: string | null;
  changed_area_pct?: number | null;
  device?: string | null;
  ranLocally?: boolean;
};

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
  thread: ChatTurn[];
  /** What the assistant is doing right now (from the backend), while busy. */
  stage: string | null;
  /** The subject inserted last, while it can still be moved. */
  layer: Placement | null;
  /** Amount of the last background blur, while it can still be changed. */
  blur: number | null;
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
  onBlur: (amount: number) => void;
  onRemovePainted: () => void;
  onRun: (instruction: string, referencePaths: string[]) => void;
  onClearThread: () => void;
  onAuto: () => void;
  onAiUndo: () => void;
  onPickReference: () => Promise<string | null>;
  onOpenSettings: () => void;
};

const fileName = (path: string) => splitPath(path).name;

export function AssistantPanel(p: Props) {
  const { info, ai } = p;
  const [draft, setDraft] = useState("");
  const [references, setReferences] = useState<string[]>([]);
  const [picking, setPicking] = useState(false);
  const elapsed = useElapsed(p.assistantBusy);
  const elapsedRemove = useElapsed(p.removeBusy);
  const composerRef = useRef<HTMLTextAreaElement>(null);
  const endRef = useRef<HTMLDivElement>(null);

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
  else if (!anyKey) blocked = "Cần Claude Code (hoặc khoá một dịch vụ tạo ảnh) để trò chuyện với trợ lý.";

  const busy = p.assistantBusy || p.autoBusy || p.aiUndoBusy || p.layerBusy || p.removeBusy;
  const working = p.assistantBusy || p.removeBusy;

  // The reply the user is answering now, and what it asked for.
  const last = p.thread.length > 0 ? p.thread[p.thread.length - 1] : null;
  const lastReply = last && last.role === "assistant" ? last : null;
  const asks = lastReply?.asks ?? [];

  // Answering a request needs no words: the photo or the painted area says it.
  const fallback =
    references.length > 0 && (asks.includes("reference_image") || asks.includes("image_key"))
      ? SENT_PHOTO
      : p.maskPct > 0 && asks.includes("painted_mask")
        ? SENT_MASK
        : "";
  const message = draft.trim() || fallback;
  const canSend = !blocked && !busy && message !== "";

  // Inserting or replacing the background needs the photo the content comes from.
  const wantsPhoto = /ghép|chèn|thêm (người|vật)|đưa .* vào|ảnh (2|hai|mẫu|tham chiếu)|thay nền|đổi nền|phông/i.test(draft);
  const needsReference = wantsPhoto && references.length === 0;

  // Keep the newest message in view.
  useEffect(() => {
    endRef.current?.scrollIntoView({ block: "nearest" });
  }, [p.thread.length, working]);

  const send = (text: string, refs: string[]) => {
    if (blocked || busy || text === "") return;
    p.onRun(text, refs);
    setDraft("");
  };

  const pick = async (): Promise<string[] | null> => {
    if (picking || references.length >= MAX_REFERENCES) return null;
    setPicking(true);
    try {
      const path = await p.onPickReference();
      if (!path) return null;
      const next = references.includes(path) ? references : [...references, path];
      setReferences(next);
      return next;
    } finally {
      setPicking(false);
    }
  };

  // The reply asked for a photo: picking one answers it straight away.
  const pickAndAnswer = async () => {
    const refs = await pick();
    if (refs) send(draft.trim() || SENT_PHOTO, refs);
  };

  const retry = (index: number) => {
    const asked = p.thread
      .slice(0, index)
      .reverse()
      .find((t) => t.role === "user");
    if (!asked) return;
    if (asked.local) p.onRemovePainted();
    else send(asked.text, asked.refs ?? []);
  };

  const planSteps = p.schema
    .map((spec, i) => ({ spec, step: p.recipe.steps[i] }))
    .filter((x) => x.step !== undefined && isStepActive(x.spec, x.step));

  // After undo (or a full reset) no step carries a reason any more: the plan text no longer describes the recipe.
  const plan = p.plan && p.recipe.steps.some((s) => !!s.why) ? p.plan : null;

  const exifRows = pickExif(info.exif);
  const placeholder =
    asks.includes("answer") || (lastReply && !lastReply.error)
      ? "Trả lời trợ lý, hoặc yêu cầu việc khác…"
      : "Ví dụ: làm ảnh tươi hơn nhưng vẫn tự nhiên";

  return (
    <aside className="panel panel--left" aria-label="Trợ lý và thông tin ảnh">
      <div className="panel__scroll">
        <section className="assistant" aria-labelledby="assistant-title">
          <div className="assistant__head">
            <h2 className="panel__title" id="assistant-title">
              <Sparkles size={15} aria-hidden="true" />
              Trợ lý chỉnh ảnh
            </h2>
            {p.thread.length > 0 && (
              <button
                type="button"
                className="btn btn--ghost btn--small"
                onClick={p.onClearThread}
                disabled={working}
                title="Xoá cuộc trò chuyện để trợ lý bắt đầu lại từ đầu (ảnh giữ nguyên)"
              >
                <RotateCcw size={13} aria-hidden="true" />
                Bắt đầu lại
              </button>
            )}
          </div>

          {p.thread.length === 0 ? (
            <>
              <p className="muted small">
                Viết điều bạn muốn làm với ảnh. Trợ lý có thể hỏi lại; bạn trả lời ngay ở ô bên dưới, hoặc bấm nút đi kèm câu
                trả lời (chọn ảnh mẫu, tô vùng…).
              </p>
              <div className="chips" aria-label="Gợi ý">
                {EXAMPLES.map((ex) => (
                  <button
                    key={ex}
                    type="button"
                    className="chip"
                    disabled={working}
                    onClick={() => {
                      setDraft(ex);
                      composerRef.current?.focus();
                    }}
                  >
                    {ex}
                  </button>
                ))}
              </div>
            </>
          ) : (
            <ol className="chat" aria-label="Cuộc trò chuyện" aria-live="polite">
              {p.thread.map((t, i) => (
                <li key={t.id} className={`chat__msg chat__msg--${t.error ? "error" : t.role}`}>
                  {t.role === "assistant" && <span className="chat__who">{t.error ? "Chưa làm được" : "Trợ lý"}</span>}
                  <p className="chat__text">{t.text}</p>
                  {t.role === "user" && ((t.refs?.length ?? 0) > 0 || t.masked) && (
                    <ul className="chat__attach">
                      {(t.refs ?? []).map((r) => (
                        <li key={r} title={r}>
                          <Paperclip size={11} aria-hidden="true" />
                          {fileName(r)}
                        </li>
                      ))}
                      {t.masked && (
                        <li>
                          <Brush size={11} aria-hidden="true" />
                          vùng đã tô
                        </li>
                      )}
                    </ul>
                  )}
                  {t.role === "assistant" && !t.error && <ReplyFacts turn={t} />}
                  {t === lastReply && !working && (
                    <ReplyActions
                      turn={t}
                      canPick={!picking && references.length < MAX_REFERENCES && !blocked}
                      brushOn={p.brushOn}
                      onPick={() => void pickAndAnswer()}
                      onBrush={() => {
                        p.onBrushOn(true);
                        composerRef.current?.focus();
                      }}
                      onAnswer={() => composerRef.current?.focus()}
                      onSettings={p.onOpenSettings}
                      onRetry={() => retry(i)}
                    />
                  )}
                </li>
              ))}
              {working && (
                <li className="chat__msg chat__msg--assistant chat__msg--pending" role="status">
                  <span className="chat__who">Trợ lý</span>
                  <p className="chat__text">
                    <span className="spinner" aria-hidden="true" />{" "}
                    {p.stage ?? (p.removeBusy ? "Đang xoá trên máy…" : "Đang xem ảnh…")}
                  </p>
                  <p className="muted small">
                    {p.removeBusy ? elapsedRemove : elapsed} giây. Chỉnh tông màu thường mất 10–40 giây; xoá, ghép hoặc đổi
                    nền chạy trên máy mất thêm khoảng một phút.
                  </p>
                </li>
              )}
            </ol>
          )}
          <div ref={endRef} />

          <div className="composer">
            {references.length > 0 && (
              <ul className="reflist" aria-label="Ảnh mẫu đính kèm">
                {references.map((path) => (
                  <li key={path} className="reflist__item">
                    <Paperclip size={12} aria-hidden="true" />
                    <span className="reflist__name" title={path}>
                      {fileName(path)}
                    </span>
                    <button
                      type="button"
                      className="icon-btn icon-btn--small"
                      aria-label={`Bỏ ảnh mẫu ${fileName(path)}`}
                      title="Bỏ ảnh này"
                      disabled={working}
                      onClick={() => setReferences((list) => list.filter((x) => x !== path))}
                    >
                      <X size={13} aria-hidden="true" />
                    </button>
                  </li>
                ))}
              </ul>
            )}
            {needsReference && (
              <p className="small hint-warn" role="status">
                Việc này cần một ảnh để lấy nội dung (người cần ghép, hay nền mới). Bấm “Ảnh mẫu” để chọn; có ảnh thì làm ngay
                trên máy, không cần khoá.
              </p>
            )}
            <textarea
              ref={composerRef}
              id="assistant-instruction"
              className="textarea"
              aria-label="Tin nhắn cho trợ lý"
              rows={p.thread.length > 0 ? 2 : 3}
              value={draft}
              placeholder={placeholder}
              disabled={p.assistantBusy}
              onChange={(e) => setDraft(e.currentTarget.value)}
              onKeyDown={(e) => {
                // Enter sends, Shift+Enter starts a new line; never while an IME is composing.
                if (e.key === "Enter" && !e.shiftKey && !e.nativeEvent.isComposing) {
                  e.preventDefault();
                  if (canSend) send(message, references);
                }
              }}
            />
            <div className="composer__bar">
              <button
                type="button"
                className="btn btn--ghost btn--small"
                onClick={() => void pick()}
                disabled={picking || working || references.length >= MAX_REFERENCES}
                title={`Đính kèm ảnh mẫu: người hay vật cần ghép, hoặc nền mới. Tối đa ${MAX_REFERENCES} ảnh.`}
              >
                <ImagePlus size={13} aria-hidden="true" />
                Ảnh mẫu
              </button>
              <button
                type="button"
                className={`btn btn--ghost btn--small${p.brushOn ? " is-active" : ""}`}
                aria-pressed={p.brushOn}
                onClick={() => p.onBrushOn(!p.brushOn)}
                disabled={p.assistantBusy}
                title="Bật cọ rồi tô lên ảnh: vật cần xoá, hoặc vùng được phép thay đổi"
              >
                <Brush size={13} aria-hidden="true" />
                {p.brushOn ? "Đang tô" : "Tô vùng"}
              </button>
              <button
                type="button"
                className="btn btn--primary btn--small composer__send"
                disabled={!canSend}
                onClick={() => send(message, references)}
                title="Gửi (Enter). Xuống dòng: Shift+Enter"
              >
                {p.assistantBusy ? <span className="spinner" aria-hidden="true" /> : <SendHorizontal size={14} aria-hidden="true" />}
                Gửi
              </button>
            </div>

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
            {(p.brushOn || p.maskPct > 0) && (
              <p className="muted small">
                {p.maskPct > 0
                  ? `Đã tô khoảng ${p.maskPct < 1 ? "<1" : Math.round(p.maskPct)}% khung hình; vùng này đi kèm tin nhắn tiếp theo. Phần còn lại giữ nguyên.`
                  : "Tô lên ảnh: vật cần xoá, hoặc vùng được phép thay đổi."}
              </p>
            )}
            {p.maskPct > 0 && (
              <button
                type="button"
                className="btn btn--small"
                disabled={busy}
                onClick={p.onRemovePainted}
                title="Xoá vật trong vùng đã tô và dựng lại nền bằng model trên máy, không cần Claude, không gửi ảnh đi đâu"
              >
                {p.removeBusy ? <span className="spinner" aria-hidden="true" /> : <Scissors size={13} aria-hidden="true" />}
                {p.removeBusy ? `Đang xoá… ${elapsedRemove} giây` : "Xoá vùng đã tô (trên máy)"}
              </button>
            )}
          </div>

          {blocked ? (
            <div className="notice">
              <p>{blocked}</p>
              {!claudeReady && p.maskPct > 0 && <p className="small">Không cần Claude: “Xoá vùng đã tô” chạy hoàn toàn trên máy.</p>}
              <button type="button" className="btn btn--small" onClick={p.onOpenSettings}>
                Mở Cài đặt
              </button>
            </div>
          ) : (
            !working && (
              <p className="muted small privacy">
                Mỗi tin nhắn gửi bản thu nhỏ của ảnh
                {references.length > 0 ? " và ảnh mẫu" : ""} tới: <strong>{services.join(", ")}</strong>.
                {claudeReady && " Xoá vật, ghép người và đổi nền chạy bằng model trên máy."}
                {!claudeReady && " Chưa cài Claude Code nên trợ lý không thể lập kế hoạch."}
              </p>
            )
          )}

          <button type="button" className="btn btn--block" onClick={p.onAuto} disabled={busy}>
            {p.autoBusy && <span className="spinner" aria-hidden="true" />}
            Tự động nâng cấp (không cần mạng)
          </button>
        </section>

        {(p.layer || p.blur != null || info.ai_edits > 0) && (
          <section className="section" aria-label="Kết quả trợ lý">
            {p.blur != null && (
              <BlurControls amount={p.blur} busy={p.layerBusy} disabled={busy && !p.layerBusy} onChange={p.onBlur} />
            )}
            {p.layer && (
              <LayerControls placement={p.layer} busy={p.layerBusy} disabled={busy && !p.layerBusy} onPlace={p.onPlaceLayer} />
            )}
            {info.ai_edits > 0 && (
              <div className="notice notice--neutral">
                <p>
                  Ảnh nền đã qua {info.ai_edits} lần chỉnh sửa bằng AI. Các lần này không nằm trong Hoàn tác/Làm lại của thanh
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

/** Where the work ran and what it touched, under a reply. */
function ReplyFacts({ turn }: { turn: ChatTurn }) {
  const lines: string[] = [];
  if (turn.device) lines.push(`Model chạy trên máy (${turn.device}); ảnh không được gửi đi cho bước này.`);
  else if (turn.ranLocally) lines.push("Chạy trên máy; ảnh không được gửi đi.");
  if (turn.provider) lines.push(`Model sinh ảnh: ${turn.provider}${turn.model ? ` (${turn.model})` : ""}.`);
  if (turn.changed_area_pct != null)
    lines.push(`Đã vẽ lại khoảng ${turn.changed_area_pct.toFixed(1).replace(".", ",")}% khung hình.`);
  if (lines.length === 0) return null;
  return <p className="chat__meta">{lines.join(" ")}</p>;
}

type ActionProps = {
  turn: ChatTurn;
  canPick: boolean;
  brushOn: boolean;
  onPick: () => void;
  onBrush: () => void;
  onAnswer: () => void;
  onSettings: () => void;
  onRetry: () => void;
};

/** Buttons that give the assistant what its last reply asked for. */
function ReplyActions({ turn, canPick, brushOn, onPick, onBrush, onAnswer, onSettings, onRetry }: ActionProps) {
  const asks = turn.asks ?? [];
  const wantsPhoto = asks.includes("reference_image") || asks.includes("image_key");
  if (!turn.error && asks.length === 0) return null;
  return (
    <div className="chat__actions">
      {turn.error && (
        <button type="button" className="btn btn--small" onClick={onRetry}>
          <RotateCcw size={13} aria-hidden="true" />
          Thử lại
        </button>
      )}
      {wantsPhoto && (
        <button
          type="button"
          className={`btn btn--small${asks.includes("reference_image") ? " btn--primary" : ""}`}
          onClick={onPick}
          disabled={!canPick}
          title="Chọn ảnh trên máy; ảnh được gửi kèm câu trả lời ngay"
        >
          <ImagePlus size={13} aria-hidden="true" />
          Chọn ảnh mẫu…
        </button>
      )}
      {asks.includes("painted_mask") && (
        <button type="button" className="btn btn--small btn--primary" onClick={onBrush} disabled={brushOn}>
          <Brush size={13} aria-hidden="true" />
          {brushOn ? "Tô lên ảnh rồi bấm Gửi" : "Tô vùng trên ảnh"}
        </button>
      )}
      {asks.includes("answer") && (
        <button type="button" className="btn btn--small" onClick={onAnswer}>
          <MessageSquareReply size={13} aria-hidden="true" />
          Trả lời
        </button>
      )}
      {asks.includes("models") && (
        <button type="button" className="btn btn--small btn--primary" onClick={onSettings}>
          <Download size={13} aria-hidden="true" />
          Tải model (một lần)
        </button>
      )}
      {asks.includes("image_key") && (
        <button type="button" className="btn btn--small" onClick={onSettings}>
          <KeyRound size={13} aria-hidden="true" />
          Nhập khoá
        </button>
      )}
    </div>
  );
}
