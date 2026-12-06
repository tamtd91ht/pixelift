import { useEffect, useRef, type CSSProperties } from "react";

type Props = {
  id?: string;
  min: number;
  max: number;
  step: number;
  value: number;
  /** Fill starts here: 0 for bipolar ranges (min < 0 < max), otherwise min. */
  origin?: number;
  ariaLabel?: string;
  title?: string;
  compact?: boolean;
  /** Fires on every tick while dragging or on each key press. */
  onInput: (value: number) => void;
  /** Fires once when the interaction ends (pointer released, key pressed, focus lost). */
  onCommit: () => void;
  /** Double-click resets. */
  onReset?: () => void;
};

/**
 * A native range input (so keyboard and assistive tech work as expected) with
 * a custom-drawn track whose fill can start from the centre.
 */
export function Slider(props: Props) {
  const { id, min, max, step, value, ariaLabel, title, compact, onInput, onCommit, onReset } = props;
  const inputRef = useRef<HTMLInputElement>(null);
  const commitRef = useRef(onCommit);
  commitRef.current = onCommit;

  // React's onChange is the DOM "input" event. The DOM "change" event fires
  // exactly once when a drag is released (and per key press), which is the
  // moment a history entry should be committed.
  useEffect(() => {
    const el = inputRef.current;
    if (!el) return;
    const commit = () => commitRef.current();
    el.addEventListener("change", commit);
    el.addEventListener("blur", commit);
    return () => {
      el.removeEventListener("change", commit);
      el.removeEventListener("blur", commit);
    };
  }, []);

  const span = max - min || 1;
  const origin = props.origin ?? (min < 0 && max > 0 ? 0 : min);
  const a = (Math.min(origin, value) - min) / span;
  const b = (Math.max(origin, value) - min) / span;
  const style = { "--a": a, "--b": b } as CSSProperties;
  const bipolar = origin > min && origin < max;

  return (
    <div className={`slider${compact ? " slider--compact" : ""}`} style={style} title={title}>
      <div className="slider__track" aria-hidden="true">
        <div className="slider__fill" />
        {bipolar && <div className="slider__origin" style={{ "--o": (origin - min) / span } as CSSProperties} />}
      </div>
      <input
        ref={inputRef}
        id={id}
        className="slider__input"
        type="range"
        min={min}
        max={max}
        step={step}
        value={value}
        aria-label={ariaLabel}
        onChange={(e) => onInput(Number(e.currentTarget.value))}
        onDoubleClick={onReset}
      />
    </div>
  );
}
