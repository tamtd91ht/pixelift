import { useEffect, useRef, useState } from "react";
import { FlipHorizontal2 } from "lucide-react";
import type { Placement } from "../lib/types";
import { Slider } from "./Slider";

type Field = {
  key: Exclude<keyof Placement, "flip">;
  label: string;
  min: number;
  max: number;
  step: number;
  format: (v: number) => string;
};

const pct = (v: number) => `${Math.round(v * 100)}%`;
const signed = (v: number, digits = 1) => `${v > 0 ? "+" : ""}${v.toFixed(digits).replace(".", ",")}`;

const FIELDS: Field[] = [
  { key: "x", label: "Vị trí ngang", min: 0, max: 1, step: 0.005, format: pct },
  { key: "foot_y", label: "Điểm chạm đất", min: 0.05, max: 1, step: 0.005, format: pct },
  { key: "height", label: "Chiều cao", min: 0.03, max: 1.2, step: 0.005, format: pct },
  {
    key: "light_x",
    label: "Hướng sáng",
    min: -1,
    max: 1,
    step: 0.05,
    format: (v) => (Math.abs(v) < 0.05 ? "trước mặt" : v < 0 ? `trái ${pct(-v)}` : `phải ${pct(v)}`),
  },
  { key: "shadow", label: "Bóng đổ", min: 0, max: 1, step: 0.05, format: pct },
  { key: "harmonize", label: "Hoà vào ánh sáng cảnh", min: 0, max: 1, step: 0.05, format: pct },
  { key: "ev", label: "Độ sáng chủ thể", min: -2, max: 2, step: 0.05, format: (v) => `${signed(v)} EV` },
  { key: "warmth", label: "Ấm / lạnh", min: -1, max: 1, step: 0.05, format: (v) => signed(v, 2) },
];

type Props = {
  placement: Placement;
  busy: boolean;
  disabled: boolean;
  onPlace: (placement: Placement) => void;
};

/** Sliders for the subject the assistant inserted last; the engine re-composites on release. */
export function LayerControls({ placement, busy, disabled, onPlace }: Props) {
  const [draft, setDraftState] = useState(placement);
  const draftRef = useRef(placement);
  const setDraft = (next: Placement) => {
    draftRef.current = next;
    setDraftState(next);
  };
  // The engine may clamp or the review may move it: follow what came back.
  useEffect(() => {
    draftRef.current = placement;
    setDraftState(placement);
  }, [placement]);

  const commit = (next: Placement) => {
    if (JSON.stringify(next) !== JSON.stringify(placement)) onPlace(next);
  };

  return (
    <div className="layerbox">
      <div className="subsection__head">
        <h4 className="section__subtitle">Chủ thể vừa ghép</h4>
        {busy && <span className="spinner" aria-label="Đang ghép lại" />}
        <button
          type="button"
          className={`icon-btn icon-btn--small${draft.flip ? " is-active" : ""}`}
          aria-pressed={draft.flip}
          aria-label="Lật ngang chủ thể"
          title="Lật ngang"
          disabled={disabled}
          onClick={() => {
            const next = { ...draft, flip: !draft.flip };
            setDraft(next);
            commit(next);
          }}
        >
          <FlipHorizontal2 size={14} aria-hidden="true" />
        </button>
      </div>
      {FIELDS.map((f) => (
        <div key={f.key} className="layerbox__row">
          <label className="layerbox__label" htmlFor={`layer-${f.key}`}>
            {f.label}
          </label>
          <Slider
            id={`layer-${f.key}`}
            compact
            min={f.min}
            max={f.max}
            step={f.step}
            origin={f.min < 0 ? 0 : f.min}
            value={draft[f.key]}
            onInput={(v) => {
              if (!disabled) setDraft({ ...draftRef.current, [f.key]: v });
            }}
            onCommit={() => commit(draftRef.current)}
          />
          <span className="layerbox__value">{f.format(draft[f.key])}</span>
        </div>
      ))}
      <p className="muted small">Kéo rồi thả để ghép lại từ ảnh tách nền đã giữ; không tốn thêm lượt hỏi Claude.</p>
    </div>
  );
}
