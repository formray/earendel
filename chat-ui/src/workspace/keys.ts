import { SECTIONS, type Section } from "./layout/tabs";
import { SECTION_META } from "./sections";

export type KeyAction = { kind: "section"; section: Section } | { kind: "panel" } | { kind: "bottom" } | { kind: "sessions" };

type Keys = Pick<KeyboardEvent, "code" | "metaKey" | "ctrlKey" | "altKey" | "shiftKey">;

/** The workspace's keys, as in today's app: ⌥⌘1…⌥⌘5 a section, ⌥⌘B the panel, ⌃⌘T the bottom terminal, ⌃⌘S the sessions. */
export function keyAction(e: Keys): KeyAction | null {
  if (!e.metaKey || e.shiftKey) return null;
  if (e.altKey && !e.ctrlKey) {
    if (e.code === "KeyB") return { kind: "panel" };
    const section = SECTIONS.find((s) => e.code === `Digit${SECTION_META[s].digit}`);
    return section ? { kind: "section", section } : null;
  }
  if (e.ctrlKey && !e.altKey) {
    if (e.code === "KeyT") return { kind: "bottom" };
    if (e.code === "KeyS") return { kind: "sessions" };
  }
  return null;
}
