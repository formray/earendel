import { useSyncExternalStore } from "react";
import type { Lang } from "@/i18n/i18n";

/**
 * A chat row's age, as today's sidebar shows it (Workspace.swift `relativeAge`): «now», «5 min», «3 h», «2 d»
 * (Italian «ora», «2 g»), then the day and month. `at` and `now` are milliseconds.
 */
export function relativeAge(at: number, now: number, lang: Lang): string {
  const s = Math.max(0, (now - at) / 1000);
  if (s < 60) return lang === "it" ? "ora" : "now";
  if (s < 3600) return `${Math.floor(s / 60)} min`;
  if (s < 86400) return `${Math.floor(s / 3600)} h`;
  if (s < 7 * 86400) return `${Math.floor(s / 86400)} ${lang === "it" ? "g" : "d"}`;
  return new Intl.DateTimeFormat(lang === "it" ? "it-IT" : "en-GB", { day: "numeric", month: "short" }).format(new Date(at));
}

const listeners = new Set<() => void>();
let ticker: ReturnType<typeof setInterval> | undefined;
let minute = 0;
function subscribe(listener: () => void) {
  listeners.add(listener);
  ticker ??= setInterval(() => {
    minute = Date.now();
    listeners.forEach((l) => l());
  }, 30_000);
  return () => {
    listeners.delete(listener);
    if (!listeners.size && ticker) {
      clearInterval(ticker);
      ticker = undefined;
    }
  };
}

/** The time the rows' ages count from: one clock for every row, read again every 30 s. */
export const useRowClock = () => useSyncExternalStore(subscribe, now);

/** While no row is shown the clock is not kept: the first read takes the time again (to the 30 s). */
function now() {
  if (!ticker) minute = Math.floor(Date.now() / 30_000) * 30_000;
  return minute;
}
