import { fold } from "./registry";
import { msg } from "@/i18n/i18n";

// Settings › Shortcuts (AppShortcuts.swift): every menu shortcut, remappable, saved as today in
// `EarendelShortcuts` ({id: "command+45"}, "" for none, a missing id is the default). The stored form is
// macOS's: the modifiers by name, then the virtual key code, so a file from today's app imports as is.

/** KeyboardEvent.code → macOS virtual key code (kVK_*). */
export const KEYCODE: Record<string, number> = {
  KeyA: 0, KeyS: 1, KeyD: 2, KeyF: 3, KeyH: 4, KeyG: 5, KeyZ: 6, KeyX: 7, KeyC: 8, KeyV: 9, KeyB: 11, KeyQ: 12, KeyW: 13, KeyE: 14, KeyR: 15,
  KeyY: 16, KeyT: 17, Digit1: 18, Digit2: 19, Digit3: 20, Digit4: 21, Digit6: 22, Digit5: 23, Equal: 24, Digit9: 25, Digit7: 26, Minus: 27,
  Digit8: 28, Digit0: 29, BracketRight: 30, KeyO: 31, KeyU: 32, BracketLeft: 33, KeyI: 34, KeyP: 35, Enter: 36, KeyL: 37, KeyJ: 38,
  Quote: 39, KeyK: 40, Semicolon: 41, Backslash: 42, Comma: 43, Slash: 44, KeyN: 45, KeyM: 46, Period: 47, Tab: 48, Space: 49,
  Backquote: 50, Backspace: 51, Escape: 53, F5: 96, F6: 97, F7: 98, F3: 99, F8: 100, F9: 101, F11: 103, F13: 105, F16: 106, F14: 107,
  F10: 109, F12: 111, F15: 113, Home: 115, PageUp: 116, Delete: 117, F4: 118, End: 119, F2: 120, PageDown: 121, F1: 122,
  ArrowLeft: 123, ArrowRight: 124, ArrowDown: 125, ArrowUp: 126, F17: 64, F18: 79, F19: 80, F20: 90,
};
const NAME: Record<number, string> = {
  49: "Space", 36: "Return", 48: "Tab", 51: "⌫", 117: "⌦", 53: "Esc", 123: "←", 124: "→", 126: "↑", 125: "↓", 115: "Home", 119: "End",
  116: "Page Up", 121: "Page Down", 27: "-", 24: "=", 33: "[", 30: "]", 41: ";", 39: "'", 43: ",", 47: ".", 44: "/", 42: "\\", 50: "`",
};
for (const [code, kc] of Object.entries(KEYCODE)) {
  if (NAME[kc]) continue;
  const m = /^(?:Key|Digit)(.)$|^(F\d+)$/.exec(code);
  if (m) NAME[kc] = m[1] ?? m[2]!;
}

const MODS = [["control", "⌃", "Ctrl"], ["option", "⌥", "Alt"], ["shift", "⇧", "Shift"], ["command", "⌘", "Cmd"]] as const;
type Mod = (typeof MODS)[number][0];
export type Combo = { key: number; mods: Mod[] };

export function parseStored(stored: string): Combo | null {
  const parts = stored.split("+");
  const key = Number(parts.pop());
  if (!Number.isInteger(key) || key < 0 || key >= 128 || parts.some((p) => !MODS.some((m) => m[0] === p))) return null;
  return { key, mods: MODS.map((m) => m[0]).filter((m) => parts.includes(m)) };
}
export const stored = (c: Combo) => [...MODS.map((m) => m[0]).filter((m) => c.mods.includes(m)), String(c.key)].join("+");
export const keyName = (code: number) => NAME[code] ?? `Key ${code}`;
/** "⌃⌥Space", in the order macOS writes them. */
export const comboTitle = (c: Combo) => MODS.filter((m) => c.mods.includes(m[0])).map((m) => m[1]).join("") + keyName(c.key);
/** The keycaps one by one: ["⌘", "N"]. */
export const keycaps = (c: Combo) => [...MODS.filter((m) => c.mods.includes(m[0])).map((m) => m[1]), keyName(c.key)];
/** The shell's form (bridge `setShortcuts`): "Cmd+Shift+N". */
export const accelerator = (c: Combo) => [...MODS.filter((m) => c.mods.includes(m[0])).map((m) => m[2]), keyName(c.key) === "Space" ? "Space" : keyName(c.key)].join("+");

/** The combination a key press makes, or null for a modifier alone or a key macOS has no code for. */
export function fromEvent(e: Pick<KeyboardEvent, "code" | "metaKey" | "ctrlKey" | "altKey" | "shiftKey">): Combo | null {
  const key = KEYCODE[e.code];
  if (key === undefined) return null;
  const mods: Mod[] = [];
  if (e.ctrlKey) mods.push("control");
  if (e.altKey) mods.push("option");
  if (e.shiftKey) mods.push("shift");
  if (e.metaKey) mods.push("command");
  return { key, mods };
}

type Def = { id: string; title: string; group: string; standard: string };
const d = (id: string, title: string, group: string, standard: string): Def => ({ id, title, group, standard });

/** In the order of the menus; the defaults are the keys the app has today. */
export const SHORTCUTS: Def[] = [
  d("settings", msg("Settings"), msg("Earendel"), "command+43"),
  d("hide", msg("Hide Earendel"), msg("Earendel"), "command+4"),
  d("quit", msg("Quit Earendel"), msg("Earendel"), "command+12"),
  d("undo", msg("Undo"), msg("Edit"), "command+6"),
  d("redo", msg("Redo"), msg("Edit"), "shift+command+6"),
  d("cut", msg("Cut"), msg("Edit"), "command+7"),
  d("copy", msg("Copy"), msg("Edit"), "command+8"),
  d("paste", msg("Paste"), msg("Edit"), "command+9"),
  d("selectAll", msg("Select All"), msg("Edit"), "command+0"),
  d("find", msg("Find…"), msg("Edit"), "command+3"),
  d("findNext", msg("Find Next"), msg("Edit"), "command+5"),
  d("findPrevious", msg("Find Previous"), msg("Edit"), "shift+command+5"),
  d("goToLine", msg("Go to Line…"), msg("Edit"), "command+37"),
  // The shell's File menu (shell/core/src/shortcuts.rs DEFAULTS; the Swift app had no such entries).
  d("attachFiles", msg("Attach Files…"), msg("File"), "command+31"),
  d("stop", msg("Stop"), msg("File"), "command+47"),
  d("newSession", msg("New session"), msg("View"), "command+45"),
  d("closeTab", msg("Close Tab"), msg("View"), "command+13"),
  d("nextTab", msg("Next Tab"), msg("View"), "control+48"),
  d("previousTab", msg("Previous Tab"), msg("View"), "control+shift+48"),
  d("simpleView", msg("Simple View"), msg("View"), "command+18"),
  d("advancedView", msg("Advanced View"), msg("View"), "command+19"),
  d("toggleSessions", msg("Show or hide the sessions"), msg("View"), "control+command+1"),
  d("toggleRightColumn", msg("Show or hide the panel"), msg("View"), "option+command+11"),
  d("toggleTerminal", msg("Show or hide the terminal"), msg("View"), "control+command+17"),
  d("panelChanges", msg("Panel: Changes"), msg("View"), "option+command+18"),
  d("panelBrowser", msg("Panel: Browser"), msg("View"), "option+command+19"),
  d("panelFiles", msg("Panel: Files"), msg("View"), "option+command+20"),
  d("panelTerminal", msg("Panel: Terminal"), msg("View"), "option+command+21"),
  d("panelActivity", msg("Panel: Background activity"), msg("View"), "option+command+23"),
  d("zoomIn", msg("Zoom In"), msg("View"), "command+24"),
  d("zoomOut", msg("Zoom Out"), msg("View"), "command+27"),
  d("zoomReset", msg("Actual Size"), msg("View"), "command+29"),
  d("toggleWrap", msg("Wrap lines"), msg("View"), "option+command+6"),
  d("reload", msg("Reload"), msg("View"), "command+15"),
  d("minimize", msg("Minimize"), msg("Window"), "command+46"),
  d("help", msg("Earendel Help"), msg("Help"), "shift+command+44"),
  d("dictation", msg("Dictate in Quick Entry"), msg("Quick Entry"), "command+2"),
];

export type Saved = Record<string, string>;

/** The combination in use for `id`: the saved one, null when turned off, else the default. */
export function current(id: string, saved: Saved): Combo | null {
  const s = saved[id] ?? SHORTCUTS.find((x) => x.id === id)?.standard ?? "";
  return s ? parseStored(s) : null;
}

/** The saved map after a choice (null: no shortcut); the default removes the entry. */
export function choose(id: string, combo: Combo | null, saved: Saved): Saved {
  const next = { ...saved };
  const value = combo ? stored(combo) : "";
  if (value === SHORTCUTS.find((x) => x.id === id)?.standard) delete next[id];
  else next[id] = value;
  return next;
}

export type Reason = { text: string; vars?: Record<string, string> };

/** Why `combo` cannot go to `id`, or null (AppShortcuts.conflict). */
export function conflict(id: string, combo: Combo, saved: Saved, quickEntry: Combo | null): Reason | null {
  if (!combo.mods.some((m) => m === "command" || m === "control" || m === "option")) return { text: msg("Use at least ⌘, ⌃ or ⌥: without them the key would be typed in the text.") };
  if (combo.key === 53 || combo.key === 36) return { text: msg("{key} cannot be a menu shortcut."), vars: { key: keyName(combo.key) } };
  const key = stored(combo);
  const other = SHORTCUTS.find((x) => x.id !== id && current(x.id, saved) && stored(current(x.id, saved)!) === key);
  if (other) return { text: msg("{combo} is already “{other}”. Change that one first."), vars: { combo: comboTitle(combo), other: other.title } };
  if (quickEntry && stored(quickEntry) === key) return { text: msg("{combo} already opens Quick Entry from any app."), vars: { combo: comboTitle(combo) } };
  return null;
}

/** The shortcuts in use more than once (an import, an older choice). */
/** Why the shell's menus refused a map (bridge `ShortcutRefusal`); nothing was stored. */
export type Refusal = { id: string; reason: string; other?: string };

export function refusalText(r: Refusal, combo?: Combo): Reason {
  const keys = combo ? comboTitle(combo) : "";
  switch (r.reason) {
    case "taken":
      return { text: msg("{combo} is already “{other}”. Change that one first."), vars: { combo: keys, other: SHORTCUTS.find((s) => s.id === r.other)?.title ?? r.other ?? "" } };
    case "quick-entry":
      return { text: msg("{combo} already opens Quick Entry from any app."), vars: { combo: keys } };
    case "system":
      return { text: msg("macOS uses this key combination itself. Choose another one.") };
    case "unwritable":
      return { text: msg("Earendel could not save the shortcuts. Try again.") };
    default:
      return { text: msg("Earendel’s menus do not take this key combination. Choose another one.") };
  }
}

export function duplicates(saved: Saved): Set<string> {
  const seen = new Map<string, string[]>();
  for (const s of SHORTCUTS) {
    const c = current(s.id, saved);
    if (c) seen.set(stored(c), [...(seen.get(stored(c)) ?? []), s.id]);
  }
  return new Set([...seen.values()].filter((ids) => ids.length > 1).flat());
}

/** The rows for `query`: every word in the title, group or keys, without accents or case. */
export function searchShortcuts(query: string, saved: Saved, t: (s: string) => string = (s) => s): Def[] {
  const words = fold(query).split(/\s+/).filter(Boolean);
  return SHORTCUTS.filter((s) => {
    const c = current(s.id, saved);
    const text = fold(`${t(s.title)} ${t(s.group)} ${c ? comboTitle(c) : ""}`);
    return words.every((w) => text.includes(w));
  });
}

/** Quick Entry's own global shortcut (QuickEntryShortcut.standard is ⌃⌥Space). */
export const QUICK_ENTRY_STANDARD = "control+option+49";
