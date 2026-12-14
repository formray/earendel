import { useEffect, useLayoutEffect, useRef, useState, type ReactNode, type RefObject } from "react";
import { cx } from "./cx";

/** Motion is off when the Mac asks for less of it or Settings › Appearance «Reduce animations» is on (useLook.ts). */
export function motionReduced(): boolean {
  if (typeof document !== "undefined" && document.documentElement.dataset.reduceMotion === "true") return true;
  return typeof matchMedia === "function" && matchMedia("(prefers-reduced-motion: reduce)").matches;
}

// A duration token in ms. The build writes «220ms» as «.22s»: read the unit.
export function tokenMs(name: string, fallback: number): number {
  const v = getComputedStyle(document.documentElement).getPropertyValue(name).trim();
  const n = parseFloat(v);
  return Number.isNaN(n) ? fallback : v.endsWith("ms") ? n : n * 1000;
}
// Past the slide's own time: the content goes, and the chat column is let go, even if no transitionend comes (a hidden window).
const settleAfter = () => Math.max(tokenMs("--motion-panel", 220), tokenMs("--motion-panel-out", 160)) * 1.5;

// A column or strip starts sliding (detail: its axis and its size, positive opening, negative closing), or has stopped.
type Slide = { axis: "x" | "y"; delta: number };
const SLIDE = "earendel:slide";
export const SLID = "earendel:slid";
let sliding = 0;

/** True while a column or strip is sliding. */
export const slidingNow = () => sliding > 0;

/**
 * Runs `fn` now, or once every slide has stopped: what would measure or redraw on each of a slide's frames (the
 * message list's size, a terminal's columns) does it once, at the end. Returns a function that cancels the wait.
 */
export function afterSlide(fn: () => void): () => void {
  if (!slidingNow()) {
    fn();
    return () => {};
  }
  const go = () => {
    if (slidingNow()) return;
    window.removeEventListener(SLID, go);
    fn();
  };
  window.addEventListener(SLID, go);
  return () => window.removeEventListener(SLID, go);
}

/**
 * Keeps a centred column's text still while a column beside it slides: during the slide `--column-lock` on `ref`'s
 * element holds the width it will have at the end (opening) or has now (closing), whichever is narrower, so its lines
 * break once, not on every frame. Use with `lockedWidth` as the column's max-width.
 */
export function useSlideLock(ref: RefObject<HTMLElement | null>) {
  useEffect(() => {
    const start = (e: Event) => {
      const el = ref.current;
      const { axis, delta } = (e as CustomEvent<Slide>).detail;
      if (el && axis === "x") el.style.setProperty("--column-lock", `${Math.max(0, el.clientWidth - Math.max(0, delta))}px`);
    };
    const stop = () => !slidingNow() && ref.current?.style.removeProperty("--column-lock");
    window.addEventListener(SLIDE, start);
    window.addEventListener(SLID, stop);
    return () => {
      window.removeEventListener(SLIDE, start);
      window.removeEventListener(SLID, stop);
    };
  }, [ref]);
}

/** A centred column's max-width: `width`, or the width `useSlideLock` holds while a column beside it slides. */
export const lockedWidth = (width: string) => `min(${width}, var(--column-lock, ${width}))`;

/**
 * A column or a strip of the window that opens and closes by sliding its edge: the sidebar, the side panel, the
 * terminal. The wrapper's track goes from 0fr to 1fr (columns for `axis` x, rows for y) in --motion-panel, and back in
 * --motion-panel-out: what it holds keeps its own width, so its text never reflows while it moves, and dragging its edge
 * is not animated (the track stays 1fr). Closed, the content is unmounted once it has slid away, or kept and hidden
 * (`keep`: a Files view with an unsaved edit; the sidebar, whose long list took 100 ms to draw again on opening). It
 * takes no clicks or focus while closing; reduced motion opens and closes at once. A centred column beside it keeps its
 * text still with `useSlideLock`.
 */
export function Collapse({ open, axis = "x", keep = false, children }: { open: boolean; axis?: "x" | "y"; keep?: boolean; children: ReactNode }) {
  const [mounted, setMounted] = useState(open);
  const [wide, setWide] = useState(open);
  const box = useRef<HTMLDivElement>(null);
  const still = motionReduced();
  if (open && !mounted) setMounted(true);

  // Tell the chat column and the rest that a slide starts, with this column's own size (it keeps it while it moves).
  const first = useRef(true);
  const moving = useRef(false);
  useLayoutEffect(() => {
    if (first.current) return void (first.current = false);
    const inner = box.current?.firstElementChild?.firstElementChild;
    if (still || !(inner instanceof HTMLElement)) return;
    if (!moving.current) {
      moving.current = true;
      sliding++;
    }
    const size = axis === "x" ? inner.offsetWidth : inner.offsetHeight;
    window.dispatchEvent(new CustomEvent<Slide>(SLIDE, { detail: { axis, delta: open ? size : -size } }));
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [open]);
  const stopped = () => {
    if (!moving.current) return;
    moving.current = false;
    sliding--;
    window.dispatchEvent(new Event(SLID));
  };
  useEffect(() => () => stopped(), []);

  useEffect(() => {
    if (still) return;
    const el = box.current;
    // From 0fr, drawn once, to 1fr: the browser needs the closed track on screen to slide from it.
    let f = open ? requestAnimationFrame(() => (f = requestAnimationFrame(() => setWide(true)))) : 0;
    let over = false;
    const done = () => {
      if (over) return;
      over = true;
      if (!open) {
        setMounted(false);
        setWide(false);
      }
      stopped();
    };
    const end = (e: TransitionEvent) => e.target === el && done();
    el?.addEventListener("transitionend", end);
    const timer = window.setTimeout(done, settleAfter());
    return () => {
      cancelAnimationFrame(f);
      el?.removeEventListener("transitionend", end);
      window.clearTimeout(timer);
    };
  }, [open, still, axis]);

  // Reduced motion: shown or gone at once, no 0fr frame and no wait.
  const present = still ? open : mounted;
  if (!present && !keep) return null;
  const track = open && (still || wide) ? "1fr" : "0fr";
  return (
    <div
      ref={box}
      data-collapse={open ? "open" : "closed"}
      inert={!open}
      hidden={!open && !present}
      className={cx("grid shrink-0", axis === "x" ? "transition-[grid-template-columns]" : "transition-[grid-template-rows]")}
      style={{
        [axis === "x" ? "gridTemplateColumns" : "gridTemplateRows"]: track,
        transitionDuration: open ? "var(--motion-panel)" : "var(--motion-panel-out)",
        transitionTimingFunction: open ? "var(--ease-out-soft)" : "var(--ease-in-soft)",
      }}
    >
      <div className={cx("flex overflow-hidden", axis === "x" ? "min-w-0" : "min-h-0 flex-col")}>{children}</div>
    </div>
  );
}
