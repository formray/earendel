import { beforeEach, describe, expect, it } from "vitest";
import { applyArchive } from "./archive";
import { hostPrefsInTest } from "./hostPrefsInTest";
import { pref, PREFS, usePrefs } from "./prefs";

// Founder decision (Giuseppe, 2026-12-04, «100 è tutto piccolissimo»): the new chat opens at 110 %. Only a scale
// never chosen gets it; a person who chose one keeps it, 100 included.

const file = (scale: unknown) => JSON.stringify({ format: "earendel-settings", version: 1, settings: { EarendelInterfaceScale: scale } });

beforeEach(async () => {
  localStorage.clear();
  usePrefs.getState().load();
  await hostPrefsInTest();
});

describe("the interface scale's default", () => {
  it("is 110 % for a person who never chose one", () => {
    expect(PREFS.EarendelInterfaceScale.standard).toBe(110);
    expect(pref("EarendelInterfaceScale")).toBe(110);
  });

  it("keeps 100 % when the person chose it, in this window", () => {
    localStorage.setItem("earendel.prefs", JSON.stringify({ EarendelInterfaceScale: 100 }));
    usePrefs.getState().load();
    expect(pref("EarendelInterfaceScale")).toBe(100);
  });

  it("keeps 100 % when the host answers it", async () => {
    await hostPrefsInTest({ EarendelInterfaceScale: 100 });
    expect(pref("EarendelInterfaceScale")).toBe(100);
  });

  it("reads a settings file from the Swift app: 0 (never set there) is 110 %, an explicit 100 stays 100 %", () => {
    applyArchive(file(0));
    expect(pref("EarendelInterfaceScale")).toBe(110);
    applyArchive(file(100));
    expect(pref("EarendelInterfaceScale")).toBe(100);
    applyArchive(file(125));
    expect(pref("EarendelInterfaceScale")).toBe(125);
  });
});
