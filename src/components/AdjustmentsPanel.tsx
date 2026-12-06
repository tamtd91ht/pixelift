import { memo, useCallback, useMemo, useRef, useState } from "react";
import { ChevronDown, ChevronRight, RotateCcw } from "lucide-react";
import {
  clamp,
  defaultStep,
  formatParam,
  GROUP_LABELS,
  GROUP_ORDER,
  isStepActive,
  isStepPristine,
  replaceStep,
  snapParam,
} from "../lib/recipe";
import type { OpSpec, Recipe, Step } from "../lib/types";
import { NumberField } from "./NumberField";
import { Slider } from "./Slider";

type Mode = "transient" | "set";

type Props = {
  schema: OpSpec[];
  recipe: Recipe;
  /** "transient" = live drag (no history entry yet), "set" = one discrete history entry. */
  onChange: (recipe: Recipe, mode: Mode) => void;
  onCommit: () => void;
  onResetAll: () => void;
  canResetAll: boolean;
};

type OpCardProps = {
  spec: OpSpec;
  step: Step;
  index: number;
  onStep: (index: number, step: Step, mode: Mode) => void;
  onCommit: () => void;
};

const OpCard = memo(function OpCard({ spec, step, index, onStep, onCommit }: OpCardProps) {
  const active = isStepActive(spec, step);
  const pristine = isStepPristine(spec, step);
  const baseId = `op-${spec.op}`;
  const setParam = (name: string, value: number, mode: Mode) =>
    onStep(index, { ...step, params: { ...step.params, [name]: value } }, mode);

  return (
    <section className={`op${step.enabled ? "" : " op--off"}`} aria-label={spec.label}>
      <header className="op__head">
        <button
          type="button"
          role="switch"
          aria-checked={step.enabled}
          aria-label={`${step.enabled ? "Tắt" : "Bật"} bước ${spec.label}`}
          title={step.enabled ? "Đang bật: bấm để tắt bước này" : "Đang tắt: bấm để bật bước này"}
          className="switch"
          onClick={() => onStep(index, { ...step, enabled: !step.enabled }, "set")}
        >
          <span className="switch__knob" />
        </button>
        <h4 className="op__title" title={spec.description}>
          {spec.label}
        </h4>
        {active && <span className="op__dot" title="Bước này đang tác động lên ảnh" />}
        <button
          type="button"
          className="icon-btn icon-btn--small"
          aria-label={`Đặt lại ${spec.label}`}
          title="Đặt lại bước này"
          disabled={pristine}
          onClick={() => onStep(index, defaultStep(spec), "set")}
        >
          <RotateCcw size={13} aria-hidden="true" />
        </button>
      </header>

      <div className="op__body">
        {spec.params.map((p) => {
          const id = `${baseId}-${p.name}`;
          const value = step.params[p.name] ?? p.default;
          return (
            <div className="param" key={p.name}>
              <label className="param__label" htmlFor={id}>
                {p.label}
              </label>
              <NumberField
                className="param__value"
                value={value}
                step={p.step}
                format={(v) => formatParam(p, v)}
                ariaLabel={`${spec.label}: ${p.label} (giá trị)`}
                onCommit={(v) => setParam(p.name, snapParam(p, v), "set")}
              />
              <Slider
                id={id}
                min={p.min}
                max={p.max}
                step={p.step}
                value={value}
                title="Bấm đúp để về mặc định"
                onInput={(v) => setParam(p.name, v, "transient")}
                onCommit={onCommit}
                onReset={() => setParam(p.name, p.default, "set")}
              />
            </div>
          );
        })}

        <div className="param param--strength">
          <label className="param__label" htmlFor={`${baseId}-strength`}>
            Cường độ
          </label>
          <NumberField
            className="param__value"
            value={Math.round(step.strength * 100)}
            step={1}
            suffix="%"
            format={(v) => String(v)}
            ariaLabel={`${spec.label}: cường độ (phần trăm)`}
            onCommit={(v) => onStep(index, { ...step, strength: clamp(Math.round(v), 0, 100) / 100 }, "set")}
          />
          <Slider
            id={`${baseId}-strength`}
            compact
            min={0}
            max={100}
            step={1}
            value={Math.round(step.strength * 100)}
            title="Mức áp dụng của cả bước. Bấm đúp để về 100%"
            onInput={(v) => onStep(index, { ...step, strength: v / 100 }, "transient")}
            onCommit={onCommit}
            onReset={() => onStep(index, { ...step, strength: 1 }, "set")}
          />
        </div>

        {step.why && <p className="op__why">{step.why}</p>}
      </div>
    </section>
  );
});

export function AdjustmentsPanel({ schema, recipe, onChange, onCommit, onResetAll, canResetAll }: Props) {
  const [collapsed, setCollapsed] = useState<ReadonlySet<string>>(new Set());

  // Stable callback for the memoised cards; reads the latest recipe through a ref.
  const latest = useRef({ recipe, onChange });
  latest.current = { recipe, onChange };
  const onStep = useCallback((index: number, step: Step, mode: Mode) => {
    const cur = latest.current;
    cur.onChange(replaceStep(cur.recipe, index, step), mode);
  }, []);

  // Schema order is preserved inside each group; known groups first, unknown ones after.
  const groups = useMemo(() => {
    const names: string[] = [...GROUP_ORDER];
    for (const s of schema) if (!names.includes(s.group)) names.push(s.group);
    return names
      .map((name) => ({
        name,
        items: schema.map((spec, index) => ({ spec, index })).filter((x) => x.spec.group === name),
      }))
      .filter((g) => g.items.length > 0);
  }, [schema]);

  const toggle = (name: string) =>
    setCollapsed((prev) => {
      const next = new Set(prev);
      if (next.has(name)) next.delete(name);
      else next.add(name);
      return next;
    });

  return (
    <aside className="panel panel--right" aria-label="Điều chỉnh">
      <div className="panel__head">
        <h2 className="panel__title">Điều chỉnh</h2>
        <button type="button" className="btn btn--ghost btn--small" onClick={onResetAll} disabled={!canResetAll}>
          <RotateCcw size={13} aria-hidden="true" />
          Đặt lại tất cả
        </button>
      </div>
      <div className="panel__scroll">
        {groups.map((g) => {
          const open = !collapsed.has(g.name);
          const activeCount = g.items.filter((x) => {
            const st = recipe.steps[x.index];
            return st !== undefined && isStepActive(x.spec, st);
          }).length;
          return (
            <section className="group" key={g.name}>
              <h3 className="group__heading">
                <button
                  type="button"
                  className="group__toggle"
                  aria-expanded={open}
                  aria-controls={`group-${g.name}`}
                  onClick={() => toggle(g.name)}
                >
                  {open ? <ChevronDown size={14} aria-hidden="true" /> : <ChevronRight size={14} aria-hidden="true" />}
                  <span>{GROUP_LABELS[g.name] ?? g.name}</span>
                  {activeCount > 0 && (
                    <span className="group__count" title={`${activeCount} bước đang tác động`}>
                      {activeCount}
                    </span>
                  )}
                </button>
              </h3>
              <div id={`group-${g.name}`} hidden={!open}>
                {g.items.map(({ spec, index }) => {
                  const step = recipe.steps[index];
                  if (!step) return null;
                  return <OpCard key={spec.op} spec={spec} step={step} index={index} onStep={onStep} onCommit={onCommit} />;
                })}
              </div>
            </section>
          );
        })}
      </div>
    </aside>
  );
}
