import { Activity, Folder, GitCompareArrows, Globe, SquareTerminal, type LucideIcon } from "lucide-react";
import type { Section } from "./layout/tabs";

/** Each section's tab title, icon and key (⌥⌘ plus the digit), in the «+» menu's order. */
export const SECTION_META: Record<Section, { title: string; icon: LucideIcon; digit: string }> = {
  changes: { title: "Changes", icon: GitCompareArrows, digit: "1" },
  browser: { title: "Browser", icon: Globe, digit: "2" },
  files: { title: "Files", icon: Folder, digit: "3" },
  terminal: { title: "Terminal", icon: SquareTerminal, digit: "4" },
  activity: { title: "Background activity", icon: Activity, digit: "5" },
};
