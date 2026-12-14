import { useEffect, useRef } from "react";
import { cx } from "@/kit";
import type { Sky } from "./motion";
import { SkyRenderer } from "./sky";

/** The prototype's static skies: what shows under the shader, and alone without it. */
const STATIC_SKY: Record<Sky, string> = {
  nebulosa: "radial-gradient(ellipse at 83% 30%, var(--setup-nebula-core) 0%, var(--setup-nebula-mid) 32%, var(--setup-night) 73%)",
  polvere: "radial-gradient(ellipse at 83% 30%, var(--setup-dust-core) 0%, var(--setup-dust-mid) 32%, var(--setup-night) 73%)",
};
/** The reading side stays calm: dark on the left, open on the right and at the top. */
const SHADE =
  "linear-gradient(90deg, rgb(var(--setup-shade) / .8), rgb(var(--setup-shade) / .58) 45%, rgb(var(--setup-shade) / .04) 100%), linear-gradient(0deg, rgb(var(--setup-shade) / .77), transparent 38%, transparent 78%, rgb(var(--setup-shade) / .13))";
const GRAIN =
  "url(\"data:image/svg+xml,%3Csvg viewBox='0 0 180 180' xmlns='http://www.w3.org/2000/svg'%3E%3Cfilter id='n'%3E%3CfeTurbulence type='fractalNoise' baseFrequency='.89' numOctaves='3' stitchTiles='stitch'/%3E%3C/filter%3E%3Cpath fill='%23fff' filter='url(%23n)' opacity='.8' d='M0 0h180v180H0z'/%3E%3C/svg%3E\")";

/**
 * The decorative sky behind the first-start screen (SetupBackdrop.swift): the approved shader on a
 * canvas, its shade and film grain. It never reads the setup's state; the screen tells it only which
 * sky, whether it moves and whether a switch fades.
 */
export function Backdrop({ sky, running, fade, reduced, onRenderer }: { sky: Sky; running: boolean; fade: boolean; reduced: boolean; onRenderer: (available: boolean) => void }) {
  const canvas = useRef<HTMLCanvasElement>(null);
  const previous = useRef<HTMLCanvasElement>(null);
  const renderer = useRef<SkyRenderer | null>(null);
  const first = useRef({ sky, onRenderer });

  useEffect(() => {
    if (!canvas.current || !previous.current) return;
    const r = new SkyRenderer(canvas.current, previous.current, first.current.sky, undefined, first.current.onRenderer);
    renderer.current = r;
    first.current.onRenderer(r.available);
    const resize = () => r.resize();
    window.addEventListener("resize", resize);
    return () => {
      window.removeEventListener("resize", resize);
      r.destroy();
      renderer.current = null;
    };
  }, []);
  useEffect(() => renderer.current?.setSky(sky, fade), [sky, fade]);
  useEffect(() => renderer.current?.setRunning(running), [running]);

  return (
    <div aria-hidden className="pointer-events-none fixed inset-0 -z-10 bg-(--setup-night)">
      <div className="absolute inset-0" style={{ background: STATIC_SKY[sky] }}>
        <canvas ref={canvas} className={cx("block size-full", reduced && "saturate-[.85]")} />
        <canvas ref={previous} className="absolute inset-0 size-full opacity-0" />
      </div>
      <div className="absolute inset-0" style={{ background: SHADE }} />
      <div className="absolute inset-0 opacity-[.085]" style={{ backgroundImage: GRAIN, backgroundSize: "180px" }} />
    </div>
  );
}
