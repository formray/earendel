import { PREFS, setPref, usePrefs, type PrefKey, type PrefValue, type PrefValues } from "./prefs";

// The three window layouts (LayoutPresets.swift): no key of their own, only combinations of the
// window's state. A layout changed by hand is none of the three.

export const LAYOUTS = ["simple", "develop", "focus"] as const;
export type Layout = (typeof LAYOUTS)[number];

const STATE: Record<Layout, { mode: "simple" | "advanced"; sessions: boolean; panel: boolean; terminalBottom: boolean }> = {
  simple: { mode: "simple", sessions: true, panel: false, terminalBottom: false },
  develop: { mode: "advanced", sessions: true, panel: true, terminalBottom: true },
  focus: { mode: "simple", sessions: false, panel: false, terminalBottom: false },
};

export function applyLayout(l: Layout) {
  const s = STATE[l];
  setPref("EarendelViewMode", s.mode);
  setPref("EarendelRightColumn", s.panel);
  setPref("EarendelTerminalBottom", s.terminalBottom);
  if (s.terminalBottom) setPref("EarendelTerminalShown", true);
  setPref("EarendelSessionsHidden", !s.sessions);
}

/** The layout the window's state matches, or null when arranged by hand. A component passes the
 *  values it follows, so the answer changes with them. */
export function currentLayout(values: PrefValues = usePrefs.getState().values): Layout | null {
  const get = <K extends PrefKey>(k: K) => (values[k] ?? PREFS[k].standard) as PrefValue<K>;
  return (
    LAYOUTS.find((l) => {
      const s = STATE[l];
      return get("EarendelViewMode") === s.mode && !get("EarendelSessionsHidden") === s.sessions && get("EarendelRightColumn") === s.panel && get("EarendelTerminalBottom") === s.terminalBottom;
    }) ?? null
  );
}
