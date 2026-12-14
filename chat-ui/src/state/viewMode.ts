import { pref, setPref, usePref } from "@/settings/prefs";

/**
 * View › Simple ⌘1 / Advanced ⌘2 (N1.12): it changes what the window shows, never what Arc can do.
 * Advanced adds the running time in the status bar and each chat's project in the list. The choice is
 * the page key `EarendelViewMode` (prefs.ts), which Settings › Layout also sets.
 */
export type ViewMode = "simple" | "advanced";

export const getViewMode = (): ViewMode => (pref("EarendelViewMode") === "advanced" ? "advanced" : "simple");

export function setViewMode(mode: ViewMode) {
  setPref("EarendelViewMode", mode);
}

export const useViewMode = (): ViewMode => (usePref("EarendelViewMode") === "advanced" ? "advanced" : "simple");
