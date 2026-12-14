import { useStore } from "@/state/store";
import { cx } from "@/kit";
import { initialsFrom } from "./avatar";
import { usePref } from "./prefs";

// The two avatars of the chat as today (Avatars.swift): the person's initials or picture, and Arc's
// circle or particles. 6a's message rows can draw them from here.

export function PersonAvatar({ size = 28, className }: { size?: number; className?: string }) {
  const kind = usePref("EarendelPersonAvatar");
  const name = useStore((s) => s.settings?.person.name ?? "");
  const own = usePref("EarendelPersonInitials");
  const image = useStore((s) => s.settings?.avatar);
  const style = { width: size, height: size };
  if (kind === "image" && image) return <img src={image} alt="" style={style} className={cx("shrink-0 rounded-full object-cover", className)} />;
  const letters = own || initialsFrom(name);
  return (
    <span style={{ ...style, fontSize: size * 0.4 }} className={cx("inline-flex shrink-0 items-center justify-center rounded-full bg-accent-soft font-semibold text-accent", className)} aria-hidden>
      {letters || "·"}
    </span>
  );
}

export function ArcAvatar({ size = 28, kind: forced, className }: { size?: number; kind?: "circle" | "particles"; className?: string }) {
  const chosen = usePref("EarendelArcAvatar");
  const kind = forced ?? chosen;
  return (
    <svg width={size} height={size} viewBox="0 0 32 32" className={cx("shrink-0 text-accent", className)} aria-hidden>
      {kind === "circle" ? (
        <>
          <circle cx="16" cy="16" r="15" fill="currentColor" opacity="0.14" />
          <circle cx="16" cy="16" r="8.5" fill="none" stroke="currentColor" strokeWidth="2" />
          <circle cx="16" cy="16" r="2.6" fill="currentColor" />
        </>
      ) : (
        PARTICLES.map(([x, y, r], i) => <circle key={i} cx={x} cy={y} r={r} fill="currentColor" opacity={0.35 + (i % 3) * 0.25} />)
      )}
    </svg>
  );
}

/** A fixed ring of dots: the same drawing every time. */
const PARTICLES: [number, number, number][] = Array.from({ length: 14 }, (_, i) => {
  const a = (i / 14) * Math.PI * 2;
  const d = i % 2 ? 11 : 7;
  return [16 + Math.cos(a) * d, 16 + Math.sin(a) * d, i % 3 === 0 ? 2.2 : 1.5];
});
