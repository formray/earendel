import { create } from "zustand";
import { openSection } from "../store";

/** The file Files shows (relative to the project), and the folders open in its tree. */
export const useFileSelection = create<{ path: string | null; open: string[] }>(() => ({ path: null, open: [] }));

/** The folders that hold `path`, outermost first: «a/b/c.py» → «a», «a/b». */
export function parents(path: string): string[] {
  const parts = path.split("/").slice(0, -1);
  return parts.map((_, i) => parts.slice(0, i + 1).join("/"));
}

/** «Show the file in Files» (from Changes): opens Files, its folders, and previews it. */
export function revealFile(path: string) {
  useFileSelection.setState((s) => ({ path, open: [...new Set([...s.open, ...parents(path)])] }));
  openSection("files");
}
