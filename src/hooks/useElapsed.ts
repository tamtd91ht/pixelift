import { useEffect, useState } from "react";

/** Whole seconds elapsed since `active` became true; 0 when inactive. */
export function useElapsed(active: boolean): number {
  const [seconds, setSeconds] = useState(0);
  useEffect(() => {
    if (!active) {
      setSeconds(0);
      return;
    }
    const started = performance.now();
    const id = window.setInterval(() => {
      setSeconds(Math.floor((performance.now() - started) / 1000));
    }, 250);
    return () => window.clearInterval(id);
  }, [active]);
  return seconds;
}
