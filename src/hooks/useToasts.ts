import { useCallback, useEffect, useRef, useState } from "react";

export type ToastKind = "error" | "info" | "success";
export type Toast = { id: number; kind: ToastKind; message: string };

const LIFETIME_MS: Record<ToastKind, number> = { error: 12000, info: 6000, success: 6000 };

export type Toasts = {
  toasts: Toast[];
  push: (kind: ToastKind, message: string) => void;
  dismiss: (id: number) => void;
};

export function useToasts(): Toasts {
  const [toasts, setToasts] = useState<Toast[]>([]);
  const nextId = useRef(1);
  const timers = useRef(new Map<number, number>());

  const dismiss = useCallback((id: number) => {
    const t = timers.current.get(id);
    if (t !== undefined) window.clearTimeout(t);
    timers.current.delete(id);
    setToasts((list) => list.filter((x) => x.id !== id));
  }, []);

  const push = useCallback(
    (kind: ToastKind, message: string) => {
      const id = nextId.current++;
      setToasts((list) => {
        // The same message while it is still visible (e.g. a render failing on every slider tick) is shown once.
        if (list.some((x) => x.kind === kind && x.message === message)) return list;
        return [...list.slice(-4), { id, kind, message }];
      });
      // Scheduled even for a suppressed duplicate: dismissing an id that is not shown is a no-op.
      timers.current.set(id, window.setTimeout(() => dismiss(id), LIFETIME_MS[kind]));
    },
    [dismiss],
  );

  useEffect(() => {
    const map = timers.current;
    return () => {
      for (const t of map.values()) window.clearTimeout(t);
      map.clear();
    };
  }, []);

  return { toasts, push, dismiss };
}
