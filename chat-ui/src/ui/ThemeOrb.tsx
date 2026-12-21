import { useEffect, useId, useState, type ReactNode } from "react";
import { Orb } from "@yogesharc/thinking-orbs";
import { torus } from "@yogesharc/thinking-orbs/shapes";
import { usePref } from "@/settings/prefs";

type Palette = "helix" | "caldera";
type Place = "welcome" | "activity" | "sample";

export function ThemeOrb({ place, children }: { place: "welcome" | "activity"; children: ReactNode }) {
  const palette = usePref("EarendelTheme");
  const high = usePref("EarendelHighContrast");
  const reduce = usePref("EarendelReduceMotion");
  if (high || (palette !== "helix" && palette !== "caldera")) return children;
  return <PaletteOrb palette={palette} place={place} paused={reduce} />;
}

/** Only one live ornament. Samples are still, with no second motion behind chat text. */
export function PaletteOrb({ palette, place = "sample", paused = true }: {
  palette: Palette;
  place?: Place;
  paused?: boolean;
}) {
  const id = useId();
  const [still, setStill] = useState(() => window.matchMedia?.("(prefers-reduced-motion: reduce)").matches ?? false);
  useEffect(() => {
    if (place === "sample") return;
    const media = window.matchMedia?.("(prefers-reduced-motion: reduce)");
    const update = () => setStill(media.matches);
    media?.addEventListener("change", update);
    return () => media?.removeEventListener("change", update);
  }, [place]);

  const size = place === "welcome" ? 96 : place === "activity" ? 21 : 46;
  const helix = palette === "helix";
  // A gradient shared by all points makes the color follow their position in the orb.
  const look = helix
    ? { state: "background", variant: "spiral", speed: 0.9, tilt: 22 } as const
    : { state: "working", shape: torus, speed: 0.55, tilt: 17 } as const;
  return (
    <span aria-hidden="true" data-orb={palette} data-place={place} className="theme-orb" style={{ fill: `url(#${id})` }}>
      <svg width={0} height={0} className="absolute">
        <defs>
          <linearGradient id={id} gradientUnits="userSpaceOnUse" x1={size * 0.25} y1={size * 0.9} x2={size * 0.72} y2={size * 0.08}>
            <stop stopColor="var(--orb-low)" />
            <stop offset={0.45} stopColor="var(--orb-mid)" />
            <stop offset={1} stopColor="var(--orb-high)" />
          </linearGradient>
        </defs>
      </svg>
      <Orb key={String(still)} {...look} size={size} paused={paused || still}
        density={place === "welcome" ? 0.58 : 0.9} dotSize={place === "welcome" ? 1.34 : 1.12} />
    </span>
  );
}
