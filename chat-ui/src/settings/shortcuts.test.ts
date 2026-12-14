import { describe, expect, it } from "vitest";
import { accelerator, choose, comboTitle, conflict, current, duplicates, fromEvent, parseStored, refusalText, searchShortcuts, stored, QUICK_ENTRY_STANDARD } from "./shortcuts";

const ev = (code: string, mods: Partial<Record<"metaKey" | "ctrlKey" | "altKey" | "shiftKey", boolean>> = {}) => ({ code, metaKey: false, ctrlKey: false, altKey: false, shiftKey: false, ...mods });

describe("shortcuts", () => {
  it("reads and writes today's stored form", () => {
    expect(parseStored("control+option+49")).toEqual({ key: 49, mods: ["control", "option"] });
    expect(stored({ key: 45, mods: ["command", "shift"] })).toBe("shift+command+45");
    expect(parseStored("hyper+1")).toBeNull();
    expect(parseStored("command+200")).toBeNull();
    expect(comboTitle(parseStored(QUICK_ENTRY_STANDARD)!)).toBe("⌃⌥Space");
    expect(accelerator(parseStored("shift+command+45")!)).toBe("Shift+Cmd+N");
  });

  it("turns a key press into macOS's key code", () => {
    expect(fromEvent(ev("KeyN", { metaKey: true }))).toEqual({ key: 45, mods: ["command"] });
    expect(fromEvent(ev("ShiftLeft", { shiftKey: true }))).toBeNull();
  });

  it("has today's defaults, and a saved choice or none overrides them", () => {
    expect(comboTitle(current("settings", {})!)).toBe("⌘,");
    expect(comboTitle(current("toggleTerminal", {})!)).toBe("⌃⌘T");
    expect(current("settings", { settings: "" })).toBeNull();
    expect(choose("settings", parseStored("command+43"), { settings: "command+1" })).toEqual({});
    expect(choose("settings", null, {})).toEqual({ settings: "" });
  });

  it("refuses a key typed as text, a key used by another command or by Quick Entry", () => {
    expect(conflict("settings", { key: 0, mods: ["shift"] }, {}, null)?.text).toMatch(/at least/);
    expect(conflict("settings", { key: 45, mods: ["command"] }, {}, null)).toEqual({ text: "{combo} is already “{other}”. Change that one first.", vars: { combo: "⌘N", other: "New session" } });
    expect(conflict("settings", parseStored(QUICK_ENTRY_STANDARD)!, {}, parseStored(QUICK_ENTRY_STANDARD))?.text).toMatch(/Quick Entry/);
    expect(conflict("settings", { key: 32, mods: ["command", "option"] }, {}, null)).toBeNull();
  });

  it("has the shell's own menu commands too (shell/core/src/shortcuts.rs DEFAULTS)", () => {
    expect(["attachFiles", "stop", "reload"].map((id) => comboTitle(current(id, {})!))).toEqual(["⌘O", "⌘.", "⌘R"]);
    expect(conflict("settings", { key: 31, mods: ["command"] }, {}, null)?.vars).toEqual({ combo: "⌘O", other: "Attach Files…" });
  });

  it("says why the shell's menus refused a map", () => {
    const r = { key: 15, mods: ["command"] } as const;
    expect(refusalText({ id: "settings", reason: "taken", other: "reload" }, { key: 15, mods: ["command"] })).toEqual({ text: "{combo} is already “{other}”. Change that one first.", vars: { combo: "⌘R", other: "Reload" } });
    expect(refusalText({ id: "settings", reason: "quick-entry" }, { ...r, mods: [...r.mods] }).text).toBe("{combo} already opens Quick Entry from any app.");
    expect(refusalText({ id: "settings", reason: "system" }).text).toBe("macOS uses this key combination itself. Choose another one.");
    expect(refusalText({ id: "settings", reason: "unwritable" }).text).toBe("Earendel could not save the shortcuts. Try again.");
    expect(refusalText({ id: "settings", reason: "no-modifier" }).text).toBe("Earendel’s menus do not take this key combination. Choose another one.");
  });


  it("finds a shortcut used twice", () => {
    expect([...duplicates({ settings: "command+45" })].sort()).toEqual(["newSession", "settings"]);
    expect(duplicates({}).size).toBe(0);
  });

  it("searches by name, group or keys", () => {
    expect(searchShortcuts("panel files", {}).map((s) => s.id)).toEqual(["panelFiles"]);
    expect(searchShortcuts("⌃⌘t", {}).map((s) => s.id)).toEqual(["toggleTerminal"]);
  });
});
