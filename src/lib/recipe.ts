import type { OpSpec, ParamSpec, Recipe, Step } from "./types";

export const GROUP_ORDER = ["light", "color", "detail", "effects"] as const;

export const GROUP_LABELS: Record<string, string> = {
  light: "Ánh sáng",
  color: "Màu sắc",
  detail: "Chi tiết",
  effects: "Hiệu ứng",
};

export function clamp(v: number, min: number, max: number): number {
  return v < min ? min : v > max ? max : v;
}

/** Number of decimals needed to display values of a given step size. */
export function decimalsForStep(step: number): number {
  if (!Number.isFinite(step) || step <= 0) return 2;
  let d = 0;
  let s = step;
  while (d < 4 && Math.abs(s - Math.round(s)) > 1e-9) {
    s *= 10;
    d += 1;
  }
  return d;
}

/** Snap to the param's step grid (anchored at min) and clamp to its range. */
export function snapParam(spec: ParamSpec, value: number): number {
  if (!Number.isFinite(value)) return spec.default;
  let v = clamp(value, spec.min, spec.max);
  if (spec.step > 0) {
    v = spec.min + Math.round((v - spec.min) / spec.step) * spec.step;
    v = clamp(v, spec.min, spec.max);
  }
  // Remove float noise such as 0.30000000000000004.
  return Number(v.toFixed(6));
}

export function formatParam(spec: ParamSpec, value: number): string {
  const text = value.toFixed(decimalsForStep(spec.step));
  // Avoid "-0".
  return Number(text) === 0 ? text.replace("-", "") : text;
}

export function defaultStep(spec: OpSpec): Step {
  const params: Record<string, number> = {};
  for (const p of spec.params) params[p.name] = p.default;
  return { op: spec.op, params, strength: 1, enabled: true, why: null };
}

export function newSeed(): number {
  return Math.floor(Math.random() * 0x7fffffff);
}

export function defaultRecipe(schema: OpSpec[], seed: number = newSeed()): Recipe {
  return { version: 1, intent: null, seed, steps: schema.map(defaultStep) };
}

export type Normalised = {
  recipe: Recipe;
  /** Op ids present in the input that the schema does not know (or duplicates). */
  dropped: string[];
};

/**
 * Bring any recipe (from a plan, a file, or the user) into the canonical shape:
 * exactly one step per schema op, in schema order, with every param present and
 * in range. Ops missing from the input get default values (a no-op), enabled.
 */
export function normaliseRecipe(schema: OpSpec[], input: Recipe, fallbackSeed: number): Normalised {
  const rawSteps: Step[] = Array.isArray(input.steps) ? input.steps : [];
  const used = new Set<number>();
  const steps = schema.map((spec) => {
    const idx = rawSteps.findIndex((s, i) => !used.has(i) && s && s.op === spec.op);
    if (idx < 0) return defaultStep(spec);
    used.add(idx);
    const src = rawSteps[idx];
    const params: Record<string, number> = {};
    for (const p of spec.params) {
      const raw = src.params ? src.params[p.name] : undefined;
      params[p.name] =
        typeof raw === "number" && Number.isFinite(raw) ? clamp(raw, p.min, p.max) : p.default;
    }
    const strength =
      typeof src.strength === "number" && Number.isFinite(src.strength)
        ? clamp(src.strength, 0, 1)
        : 1;
    const why = typeof src.why === "string" && src.why.trim() !== "" ? src.why.trim() : null;
    return { op: spec.op, params, strength, enabled: src.enabled !== false, why };
  });
  const dropped: string[] = [];
  rawSteps.forEach((s, i) => {
    if (!used.has(i)) dropped.push(s && typeof s.op === "string" ? s.op : "?");
  });
  const seed =
    typeof input.seed === "number" && Number.isFinite(input.seed) ? Math.trunc(input.seed) : fallbackSeed;
  return {
    recipe: { version: 1, intent: input.intent ?? null, seed, steps },
    dropped,
  };
}

export function paramsAtDefault(spec: OpSpec, step: Step): boolean {
  return spec.params.every((p) => Math.abs((step.params[p.name] ?? p.default) - p.default) < 1e-9);
}

/** True when the step would actually change pixels. */
export function isStepActive(spec: OpSpec, step: Step): boolean {
  return step.enabled && step.strength > 0 && !paramsAtDefault(spec, step);
}

/** True when the step differs from a freshly reset one in any way. */
export function isStepPristine(spec: OpSpec, step: Step): boolean {
  return paramsAtDefault(spec, step) && step.enabled && step.strength === 1 && !step.why;
}

export function replaceStep(recipe: Recipe, index: number, step: Step): Recipe {
  const steps = recipe.steps.slice();
  steps[index] = step;
  return { ...recipe, steps };
}
