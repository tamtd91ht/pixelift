import { useCallback, useMemo, useReducer } from "react";
import type { Recipe } from "../lib/types";

const MAX_ENTRIES = 200;

type State = {
  past: Recipe[];
  present: Recipe | null;
  future: Recipe[];
  /**
   * While a slider is being dragged, `present` changes on every tick but the
   * history must gain only one entry. `pending` remembers the recipe from
   * before the drag started; it is pushed to `past` when the drag commits.
   */
  pending: Recipe | null;
};

type Action =
  | { type: "reset"; recipe: Recipe | null }
  | { type: "set"; recipe: Recipe }
  | { type: "transient"; recipe: Recipe }
  | { type: "commit" }
  | { type: "undo" }
  | { type: "redo" };

function push(past: Recipe[], entry: Recipe): Recipe[] {
  const next = past.length >= MAX_ENTRIES ? past.slice(past.length - MAX_ENTRIES + 1) : past.slice();
  next.push(entry);
  return next;
}

/** Fold an unfinished drag into the history so undo/redo never lose it. */
function settle(state: State): State {
  if (state.pending === null) return state;
  if (state.present === null || state.pending === state.present) return { ...state, pending: null };
  return { ...state, past: push(state.past, state.pending), future: [], pending: null };
}

function reducer(state: State, action: Action): State {
  switch (action.type) {
    case "reset":
      return { past: [], present: action.recipe, future: [], pending: null };
    case "set": {
      if (state.present === null) return { ...state, present: action.recipe };
      const before = state.pending ?? state.present;
      return { past: push(state.past, before), present: action.recipe, future: [], pending: null };
    }
    case "transient":
      if (state.present === null) return state;
      return { ...state, present: action.recipe, pending: state.pending ?? state.present };
    case "commit":
      return settle(state);
    case "undo": {
      const s = settle(state);
      if (s.present === null || s.past.length === 0) return s;
      const past = s.past.slice();
      const previous = past.pop() as Recipe;
      return { past, present: previous, future: [s.present, ...s.future], pending: null };
    }
    case "redo": {
      const s = settle(state);
      if (s.present === null || s.future.length === 0) return s;
      const [next, ...future] = s.future;
      return { past: push(s.past, s.present), present: next, future, pending: null };
    }
  }
}

export type History = {
  recipe: Recipe | null;
  canUndo: boolean;
  canRedo: boolean;
  /** Start a new document: clears the stacks. */
  reset: (recipe: Recipe | null) => void;
  /** A discrete edit: one history entry. */
  set: (recipe: Recipe) => void;
  /** A live edit during a drag: no history entry until commit(). */
  setTransient: (recipe: Recipe) => void;
  commit: () => void;
  undo: () => void;
  redo: () => void;
};

export function useHistory(): History {
  const [state, dispatch] = useReducer(reducer, { past: [], present: null, future: [], pending: null });

  const reset = useCallback((recipe: Recipe | null) => dispatch({ type: "reset", recipe }), []);
  const set = useCallback((recipe: Recipe) => dispatch({ type: "set", recipe }), []);
  const setTransient = useCallback((recipe: Recipe) => dispatch({ type: "transient", recipe }), []);
  const commit = useCallback(() => dispatch({ type: "commit" }), []);
  const undo = useCallback(() => dispatch({ type: "undo" }), []);
  const redo = useCallback(() => dispatch({ type: "redo" }), []);

  const canUndo = state.past.length > 0 || (state.pending !== null && state.pending !== state.present);
  const canRedo = state.future.length > 0 && state.pending === null;

  return useMemo(
    () => ({ recipe: state.present, canUndo, canRedo, reset, set, setTransient, commit, undo, redo }),
    [state.present, canUndo, canRedo, reset, set, setTransient, commit, undo, redo],
  );
}
