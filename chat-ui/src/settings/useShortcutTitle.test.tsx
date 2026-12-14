import { act, renderHook } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { hostPrefsInTest } from "./hostPrefsInTest";
import { setPref, usePrefs } from "./prefs";
import { useShortcutTitle } from "./useShortcutTitle";

// The keycaps other parts of the window show (6a's sidebar, N2.11) follow Settings › Shortcuts.

beforeEach(async () => {
  localStorage.clear();
  usePrefs.getState().load();
  await hostPrefsInTest();
});
afterEach(() => {
  delete (window as { earendelShell?: unknown }).earendelShell;
});

describe("a shortcut's title for the rest of the window", () => {
  it("is the default until the person changes it, and follows the change at once", () => {
    const { result } = renderHook(() => [useShortcutTitle("newSession"), useShortcutTitle("settings")]);
    expect(result.current).toEqual(["⌘N", "⌘,"]);
    act(() => setPref("EarendelShortcuts", { newSession: "shift+command+45" }));
    expect(result.current).toEqual(["⇧⌘N", "⌘,"]);
  });

  it("is null when the person turned the shortcut off, or the id is unknown", () => {
    setPref("EarendelShortcuts", { settings: "" });
    const { result } = renderHook(() => [useShortcutTitle("settings"), useShortcutTitle("noSuchCommand")]);
    expect(result.current).toEqual([null, null]);
  });

  // The host keeps the map; the shell writes it there and every window follows its `preferences.updated`.
  it("follows the host's map", async () => {
    const { result } = renderHook(() => [useShortcutTitle("newSession"), useShortcutTitle("settings")]);
    await act(() => hostPrefsInTest({ EarendelShortcuts: { newSession: "shift+command+40" } }));
    expect(result.current).toEqual(["⇧⌘K", "⌘,"]);
  });
});
