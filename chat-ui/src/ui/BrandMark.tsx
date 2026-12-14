import light from "@/assets/brand/earendel-symbol-light.svg";
import night from "@/assets/brand/earendel-symbol-night.svg";
import { cx } from "@/kit";

/**
 * Earendel's mark, the symbol of the final identity (assets/brand/final, final-1): Night on a light window,
 * Ice on a dark one. The files are the masters byte for byte (BrandMark.test.tsx), never redrawn or recoloured.
 * Each file has 32/576 of transparent padding on every side, so the visible circle is 8/9 of the box.
 */
export function BrandMark({ size, className }: { size: number; className?: string }) {
  const box = { width: size, height: size };
  return (
    <span aria-hidden className={cx("inline-flex shrink-0", className)} style={box}>
      <img src={light} alt="" draggable={false} style={box} className="block dark:hidden" />
      <img src={night} alt="" draggable={false} style={box} className="hidden dark:block" />
    </span>
  );
}
