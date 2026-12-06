import { useCallback, useEffect, useRef, useState } from "react";
import type { Backend } from "../lib/api";
import { toFrame } from "../lib/preview";
import type { PreviewFrame, Recipe } from "../lib/types";

const BUSY_DELAY_MS = 150;

/**
 * Keeps the rendered preview in step with the recipe.
 *
 * Coalescing: at most one render_preview call is in flight. While it runs,
 * newer recipes only overwrite `wanted`; when the call returns, the loop sends
 * the latest one. So dragging a slider never queues requests and the final
 * recipe always wins.
 *
 * `docId` identifies the opened image and `baseNonce` its base pixels (bumped
 * by generative edits and their undo). A response is dropped as stale when
 * either changed while it was in flight.
 */
export function usePreviewRenderer(
  backend: Backend | null,
  docId: number | null,
  baseNonce: number,
  recipe: Recipe | null,
  onError: (e: unknown) => void,
): { rendered: PreviewFrame | null; busy: boolean } {
  const [rendered, setRendered] = useState<PreviewFrame | null>(null);
  const [busy, setBusy] = useState(false);

  const wanted = useRef<{ key: string; recipe: Recipe } | null>(null);
  const running = useRef(false);
  const currentKey = useRef<string | null>(null);
  const alive = useRef(true);
  const onErrorRef = useRef(onError);
  onErrorRef.current = onError;

  useEffect(() => {
    alive.current = true;
    return () => {
      alive.current = false;
    };
  }, []);

  const pump = useCallback(async (be: Backend) => {
    if (running.current) return; // the running loop will pick up `wanted`
    running.current = true;
    // Only show the indicator when a render is slow enough to notice.
    const busyTimer = window.setTimeout(() => {
      if (alive.current) setBusy(true);
    }, BUSY_DELAY_MS);
    try {
      while (wanted.current) {
        const job = wanted.current;
        wanted.current = null;
        try {
          const img = await be.renderPreview(job.recipe);
          if (alive.current && job.key === currentKey.current) setRendered(toFrame(img));
        } catch (e) {
          if (alive.current && job.key === currentKey.current) onErrorRef.current(e);
        }
      }
    } finally {
      window.clearTimeout(busyTimer);
      running.current = false;
      if (alive.current) setBusy(false);
    }
  }, []);

  // A different image: never show the previous image's frame under the new one.
  // (A new base of the same image keeps the old frame until the new one arrives.)
  useEffect(() => {
    setRendered(null);
  }, [docId]);

  useEffect(() => {
    const key = docId === null ? null : `${docId}#${baseNonce}`;
    currentKey.current = key;
    if (!backend || key === null || recipe === null) {
      wanted.current = null;
      return;
    }
    wanted.current = { key, recipe };
    void pump(backend);
  }, [backend, docId, baseNonce, recipe, pump]);

  return { rendered, busy };
}
