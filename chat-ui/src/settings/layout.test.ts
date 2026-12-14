import { beforeEach, describe, expect, it } from "vitest";
import { applyLayout, currentLayout } from "./layout";
import { pref, setPref, usePrefs } from "./prefs";

beforeEach(() => {
  localStorage.clear();
  usePrefs.getState().load();
});

describe("window layouts", () => {
  it("starts on Simple", () => expect(currentLayout()).toBe("simple"));

  it("writes the window's state for each layout and recognises it", () => {
    applyLayout("develop");
    expect(pref("EarendelViewMode")).toBe("advanced");
    expect(pref("EarendelRightColumn")).toBe(true);
    expect(pref("EarendelTerminalShown")).toBe(true);
    expect(currentLayout()).toBe("develop");
    applyLayout("focus");
    expect(pref("EarendelSessionsHidden")).toBe(true);
    expect(currentLayout()).toBe("focus");
  });

  it("is none of the three when arranged by hand", () => {
    applyLayout("simple");
    setPref("EarendelRightColumn", true);
    expect(currentLayout()).toBeNull();
  });
});
