import { useEffect, useRef, useState } from "react";
import { Slider } from "./Slider";

type Props = {
  amount: number;
  busy: boolean;
  disabled: boolean;
  onChange: (amount: number) => void;
};

const pct = (v: number) => `${Math.round(v * 100)}%`;

/** Strength of the last background blur; the engine blurs again from the kept matte on release. */
export function BlurControls({ amount, busy, disabled, onChange }: Props) {
  const [draft, setDraftState] = useState(amount);
  const draftRef = useRef(amount);
  const setDraft = (v: number) => {
    draftRef.current = v;
    setDraftState(v);
  };
  // Follow what the engine applied (it clamps, and a newer drag may have superseded this one).
  useEffect(() => {
    draftRef.current = amount;
    setDraftState(amount);
  }, [amount]);

  const commit = () => {
    if (Math.abs(draftRef.current - amount) > 1e-3) onChange(draftRef.current);
  };

  return (
    <div className="layerbox">
      <div className="subsection__head">
        <h4 className="section__subtitle">Nền vừa làm mờ</h4>
        {busy && <span className="spinner" aria-label="Đang làm mờ lại" />}
      </div>
      <div className="layerbox__row">
        <label className="layerbox__label" htmlFor="blur-amount">
          Độ mờ nền
        </label>
        <Slider
          id="blur-amount"
          compact
          min={0}
          max={1}
          step={0.01}
          value={draft}
          onInput={(v) => {
            if (!disabled) setDraft(v);
          }}
          onCommit={commit}
          onReset={() => {
            if (disabled) return;
            setDraft(0.6);
            commit();
          }}
        />
        <span className="layerbox__value">{pct(draft)}</span>
      </div>
      <p className="muted small">
        Kéo rồi thả để làm mờ lại từ ảnh trước khi mờ, theo đúng vùng chủ thể đã tách; không chạy lại model, không tốn lượt
        hỏi Claude. 0% là nền sắc nét như cũ.
      </p>
    </div>
  );
}
