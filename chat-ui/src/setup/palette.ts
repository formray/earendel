import type { CSSProperties } from "react";

/**
 * The first-start screen's palette (SetupView.swift, design EAR-131-UX01), each colour named once.
 * It is the one stated exception to the app's theme tokens (docs/0.6.0/ui-foundation.md): the screen
 * shows before any setting exists, over its own night sky, so it does not follow the theme. Values are
 * the approved design's, unchanged; the screen uses them only as `--setup-<name>` variables.
 */
export const SETUP_PALETTE = {
  // The sky
  night: "#0a1424",
  "nebula-core": "#57504d",
  "nebula-mid": "#25374b",
  "dust-core": "#414163",
  "dust-mid": "#252b4b",
  /** The shade over the sky, as space-separated RGB for `rgb(var(--setup-shade) / alpha)`. */
  shade: "6 14 26",
  // Text, brightest first
  mark: "#f7f7fa",
  title: "#f5f5f5",
  ink: "#f4f5f7",
  amount: "#d7e0e8",
  corner: "#cfdae5",
  control: "#c1d2df",
  detail: "#c0d2e1",
  pace: "#bac8d8",
  muted: "#bac6d2",
  tagline: "#b7c8d7",
  soft: "#b4c5d5",
  footnote: "#b4c5d0",
  waiting: "#b3c4d3",
  chip: "#a9bdcd",
  mood: "#a7b9ca",
  ring: "#95adbe",
  // Accents
  ice: "#b1e0ec",
  "ice-bright": "#eaf8fc",
  focus: "#d6f5ff",
  warning: "#e9bba3",
  failure: "#f1d2bf",
  "step-ink": "#0b2032",
  "step-hole": "#101f30",
  // Surfaces and lines
  line: "rgba(213, 231, 241, 0.16)",
  hover: "rgba(213, 231, 241, 0.1)",
  panel: "rgba(8, 17, 30, 0.7)",
  "panel-strong": "rgba(8, 17, 30, 0.72)",
  well: "rgba(4, 10, 20, 0.8)",
  track: "rgba(174, 206, 227, 0.25)",
  "ice-line": "rgba(177, 224, 236, 0.4)",
  "chip-line": "rgba(177, 224, 236, 0.24)",
  "chip-fill": "rgba(177, 224, 236, 0.13)",
} as const;

export type SetupColour = keyof typeof SETUP_PALETTE;

/** The palette as the CSS variables the screen's root sets. */
export const SETUP_VARS = Object.fromEntries(Object.entries(SETUP_PALETTE).map(([name, value]) => [`--setup-${name}`, value])) as CSSProperties;

/** `var(--setup-<name>)`, for inline styles. */
export const setupColour = (name: SetupColour) => `var(--setup-${name})`;
