import { useState, type KeyboardEvent } from "react";

type Props = {
  value: number;
  /** Text shown when not editing. */
  format: (v: number) => string;
  /** Receives the parsed number; the parent clamps and snaps. */
  onCommit: (v: number) => void;
  step: number;
  ariaLabel: string;
  suffix?: string;
  className?: string;
};

/** A small editable numeric value: type and press Enter, or nudge with the arrow keys. */
export function NumberField({ value, format, onCommit, step, ariaLabel, suffix, className }: Props) {
  const [draft, setDraft] = useState<string | null>(null);

  const commit = () => {
    if (draft === null) return;
    const parsed = Number(draft.trim().replace(",", ".").replace("%", ""));
    setDraft(null);
    if (draft.trim() !== "" && Number.isFinite(parsed) && parsed !== value) onCommit(parsed);
  };

  const onKeyDown = (e: KeyboardEvent<HTMLInputElement>) => {
    if (e.key === "Enter") {
      commit();
      e.currentTarget.select();
    } else if (e.key === "Escape") {
      if (draft !== null) e.stopPropagation(); // do not also close a dialog
      setDraft(null);
    } else if (e.key === "ArrowUp" || e.key === "ArrowDown") {
      e.preventDefault();
      setDraft(null);
      onCommit(value + (e.key === "ArrowUp" ? 1 : -1) * step * (e.shiftKey ? 10 : 1));
    }
  };

  return (
    <span className={`numfield${className ? ` ${className}` : ""}`}>
      <input
        className="numfield__input"
        type="text"
        inputMode="decimal"
        spellCheck={false}
        autoComplete="off"
        aria-label={ariaLabel}
        value={draft ?? format(value)}
        onChange={(e) => setDraft(e.currentTarget.value)}
        onFocus={(e) => e.currentTarget.select()}
        onBlur={commit}
        onKeyDown={onKeyDown}
      />
      {suffix && <span className="numfield__suffix">{suffix}</span>}
    </span>
  );
}
