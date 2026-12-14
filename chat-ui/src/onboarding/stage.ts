import type { OrbState } from "@/voice/orb";

/**
 * The introduction's stage (founder, 2026-12-08: «più innovativa … con qualche animazione»): Arc is the
 * call's orb, it says each question word by word, it listens while the person types and thinks between steps.
 * Pure timings and states, so the view and the tests agree.
 */

/** Delay before each word appears and how long a word takes: about a reading voice, never slower than 2.4 s. */
export const WORD_MS = 70;
export const SAY_CAP_MS = 2400;

export const words = (text: string) => text.split(/\s+/).filter(Boolean);

/** How long Arc «speaks» a line: the last word's delay plus its own fade, capped. */
export function sayingMs(text: string): number {
  return Math.min(SAY_CAP_MS, words(text).length * WORD_MS + 300);
}

/** The delay of the n-th word, compressed so a long line still ends within the cap. */
export function wordDelay(n: number, count: number): number {
  const step = count * WORD_MS + 300 > SAY_CAP_MS ? (SAY_CAP_MS - 300) / Math.max(1, count) : WORD_MS;
  return Math.round(n * step);
}

/** The orb's state: speaking while the line comes, then listening; thinking while saving. */
export function orbMood(speaking: boolean, busy: boolean): OrbState {
  if (busy) return "thinking";
  return speaking ? "speaking" : "listening";
}

/** A keystroke lifts the orb like a voice; it falls back in about half a second. */
export const typed = (level: number) => Math.min(0.2, level + 0.06);
export const settle = (level: number, dt: number) => level * Math.exp(-dt / 0.45);

/** One star of the introduction's sky: position and size in device pixels, brightness, twinkle phase, drift. */
export type Star = { x: number; y: number; r: number; a: number; p: number; v: number };

/** The sky for a canvas of w × h device pixels: about one star per 9000 pixels, as in the approved prototype. */
export function makeStars(w: number, h: number, rand: () => number = Math.random): Star[] {
  return Array.from({ length: Math.round((w * h) / 9000) }, () => ({
    x: rand() * w,
    y: rand() * h,
    r: rand() * 1.4 + 0.3,
    a: rand() * 0.5 + 0.15,
    p: rand() * Math.PI * 2,
    v: rand() * 0.15 + 0.03,
  }));
}

/** A star drifts up and comes back in at the bottom; it stays put when motion is reduced. */
export function drift(star: Star, h: number, still: boolean): void {
  if (still) return;
  star.y -= star.v;
  if (star.y < 0) star.y = h;
}
