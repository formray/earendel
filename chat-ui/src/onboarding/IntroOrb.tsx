import { useEffect, useRef, type RefObject } from "react";
import { usePref } from "@/settings/prefs";
import { makeOrb, type OrbState } from "@/voice/orb";
import { settle } from "./stage";

/**
 * Arc in the introduction: the same orb as the voice call (voice/orb.ts), so Arc looks the same wherever it
 * talks. `mood` is the state it springs to; `level` is the person's typing (0…0.2, like a voice's rms), which
 * moves it while it listens. While it speaks, a soft syllable beat stands in for a voice. Without WebGL the
 * introduction works and shows no orb. `small` on the summary, so its whole list fits the window.
 */
export function IntroOrb({ mood, level, small = false }: { mood: OrbState; level: RefObject<number>; small?: boolean }) {
  const canvas = useRef<HTMLCanvasElement>(null);
  const moodRef = useRef(mood);
  useEffect(() => {
    moodRef.current = mood;
  }, [mood]);
  const reduce = usePref("EarendelReduceMotion");
  useEffect(() => {
    const el = canvas.current;
    if (!el) return;
    const still = reduce || !!window.matchMedia?.("(prefers-reduced-motion: reduce)").matches;
    let orb: ReturnType<typeof makeOrb> = null;
    try {
      orb = makeOrb(el, still);
    } catch {
      orb = null;
    }
    if (!orb) return;
    let frame = 0;
    let last = 0;
    const loop = (stamp: number) => {
      const dt = last ? Math.min(0.05, (stamp - last) / 1000) : 0;
      last = stamp;
      if (level.current != null) level.current = settle(level.current, dt);
      if (!document.hidden) {
        const voice = moodRef.current === "speaking" ? 0.02 + 0.05 * Math.max(0, Math.sin(stamp / 85)) * Math.abs(Math.sin(stamp / 310)) : 0;
        orb.step(moodRef.current, level.current ?? 0, voice, stamp, document.documentElement.dataset.theme !== "dark");
      }
      frame = requestAnimationFrame(loop);
    };
    frame = requestAnimationFrame(loop);
    return () => cancelAnimationFrame(frame);
  }, [level, reduce]);
  return <canvas ref={canvas} aria-hidden="true" className={small ? "mx-auto block size-24" : "mx-auto block size-40"} data-orb={mood} />;
}
