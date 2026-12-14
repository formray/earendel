import { useLayoutEffect, useRef } from "react";
import { cx } from "@/kit";

/**
 * A column's or strip's edge the person drags (pointer captured, so it follows outside the edge);
 * a double click puts the default back. Each move calls the latest `onDrag`: the one of the press still saw the
 * width of the press, so a drag stopped one step from where it began (rc.1, the side panel could not widen).
 */
export function DragEdge({ side, label, onDrag, onReset }: { side: "left" | "top"; label: string; onDrag: (delta: number) => void; onReset: () => void }) {
  const vertical = side === "left";
  const drag = useRef(onDrag);
  useLayoutEffect(() => {
    drag.current = onDrag;
  });
  return (
    <div
      role="separator"
      aria-orientation={vertical ? "vertical" : "horizontal"}
      aria-label={label}
      title={label}
      onDoubleClick={onReset}
      onPointerDown={(e) => {
        e.preventDefault();
        const el = e.currentTarget;
        el.setPointerCapture(e.pointerId);
        let last = vertical ? e.clientX : e.clientY;
        const move = (m: PointerEvent) => {
          const at = vertical ? m.clientX : m.clientY;
          drag.current(last - at);
          last = at;
        };
        const up = () => {
          el.removeEventListener("pointermove", move);
          el.removeEventListener("pointerup", up);
          el.removeEventListener("pointercancel", up);
        };
        el.addEventListener("pointermove", move);
        el.addEventListener("pointerup", up);
        el.addEventListener("pointercancel", up);
      }}
      className={cx(
        "absolute z-20 bg-transparent transition-colors hover:bg-accent/40 active:bg-accent/60",
        vertical ? "inset-y-0 -left-[3px] w-[6px] cursor-col-resize" : "inset-x-0 -top-[3px] h-[6px] cursor-row-resize",
      )}
    />
  );
}
