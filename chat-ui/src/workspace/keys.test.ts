import { describe, expect, it } from "vitest";
import { keyAction } from "./keys";

const k = (code: string, mods: { meta?: boolean; ctrl?: boolean; alt?: boolean; shift?: boolean } = {}) => ({
  code,
  metaKey: mods.meta ?? true,
  ctrlKey: mods.ctrl ?? false,
  altKey: mods.alt ?? false,
  shiftKey: mods.shift ?? false,
});

describe("keyAction", () => {
  it("⌥⌘1…⌥⌘5 open the sections in the «+» menu's order", () => {
    expect(keyAction(k("Digit1", { alt: true }))).toEqual({ kind: "section", section: "changes" });
    expect(keyAction(k("Digit3", { alt: true }))).toEqual({ kind: "section", section: "files" });
    expect(keyAction(k("Digit5", { alt: true }))).toEqual({ kind: "section", section: "activity" });
    expect(keyAction(k("Digit6", { alt: true }))).toBeNull();
  });

  it("⌥⌘B the panel, ⌃⌘T the bottom terminal, ⌃⌘S the sessions", () => {
    expect(keyAction(k("KeyB", { alt: true }))).toEqual({ kind: "panel" });
    expect(keyAction(k("KeyT", { ctrl: true }))).toEqual({ kind: "bottom" });
    expect(keyAction(k("KeyS", { ctrl: true }))).toEqual({ kind: "sessions" });
  });

  it("leaves other keys to the page", () => {
    expect(keyAction(k("KeyT"))).toBeNull();
    expect(keyAction(k("KeyB", { alt: true, meta: false }))).toBeNull();
    expect(keyAction(k("Digit1", { alt: true, shift: true }))).toBeNull();
    expect(keyAction(k("KeyS", { ctrl: true, alt: true }))).toBeNull();
  });
});
