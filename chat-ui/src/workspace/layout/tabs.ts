/** The side panel's sections, in the «+» menu's order (⌥⌘1…⌥⌘5 follow it). */
export const SECTIONS = ["changes", "browser", "files", "terminal", "activity"] as const;
export type Section = (typeof SECTIONS)[number];

export const isSection = (v: unknown): v is Section => typeof v === "string" && (SECTIONS as readonly string[]).includes(v);

/** The open tabs, in order, and the shown one. */
export type PanelTabs = { open: Section[]; selected: Section | null };

export function panelTabs(open: readonly unknown[] = [], selected?: unknown): PanelTabs {
  const kept: Section[] = [];
  for (const s of open) if (isSection(s) && !kept.includes(s)) kept.push(s);
  return { open: kept, selected: isSection(selected) && kept.includes(selected) ? selected : (kept[0] ?? null) };
}

/** Opens `s` after the others (or keeps its place) and shows it. */
export function showSection(tabs: PanelTabs, s: Section): PanelTabs {
  return { open: tabs.open.includes(s) ? tabs.open : [...tabs.open, s], selected: s };
}

/** Closes `s`; the shown tab becomes its right neighbour, else its left, else none. */
export function closeSection(tabs: PanelTabs, s: Section): PanelTabs {
  const i = tabs.open.indexOf(s);
  if (i < 0) return tabs;
  const open = tabs.open.filter((x) => x !== s);
  const selected = tabs.selected === s ? (open[Math.min(i, open.length - 1)] ?? null) : tabs.selected;
  return { open, selected };
}
