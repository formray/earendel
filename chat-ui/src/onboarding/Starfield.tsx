import { useEffect, useRef } from "react";
import { usePref } from "@/settings/prefs";
import { drift, makeStars, type Star } from "./stage";

/**
 * The introduction's sky (the approved prototype, output/intro-proposta-2026-12-08): small stars that
 * twinkle and drift slowly upwards behind Arc. Still when motion is reduced; dim and dark in the light theme.
 */
export function Starfield() {
  const canvas = useRef<HTMLCanvasElement>(null);
  const reduce = usePref("EarendelReduceMotion");
  useEffect(() => {
    const el = canvas.current;
    const ctx = el?.getContext?.("2d");
    if (!el || !ctx) return;
    const still = reduce || !!window.matchMedia?.("(prefers-reduced-motion: reduce)").matches;
    let stars: Star[] = [];
    const size = () => {
      const dpr = Math.min(window.devicePixelRatio || 1, 2);
      el.width = Math.max(1, Math.round(el.clientWidth * dpr));
      el.height = Math.max(1, Math.round(el.clientHeight * dpr));
      stars = makeStars(el.width, el.height);
    };
    size();
    window.addEventListener("resize", size);
    let frame = 0;
    const loop = (stamp: number) => {
      if (!document.hidden) {
        const light = document.documentElement.dataset.theme !== "dark";
        const dpr = Math.min(window.devicePixelRatio || 1, 2);
        ctx.clearRect(0, 0, el.width, el.height);
        for (const s of stars) {
          drift(s, el.height, still);
          const twinkle = still ? 1 : 0.6 + 0.4 * Math.sin((stamp / 1000) * 1.5 + s.p);
          ctx.fillStyle = light ? `rgba(40,40,50,${s.a * twinkle * 0.5})` : `rgba(220,230,255,${s.a * twinkle})`;
          ctx.fillRect(s.x, s.y, s.r * dpr, s.r * dpr);
        }
      }
      frame = requestAnimationFrame(loop);
    };
    frame = requestAnimationFrame(loop);
    return () => {
      cancelAnimationFrame(frame);
      window.removeEventListener("resize", size);
    };
  }, [reduce]);
  return <canvas ref={canvas} aria-hidden="true" className="pointer-events-none fixed inset-0 size-full" />;
}
