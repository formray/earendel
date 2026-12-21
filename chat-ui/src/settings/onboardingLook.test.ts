import { beforeEach, describe, expect, it, vi } from "vitest";
import type { Settings } from "@/contract";
import { useStore } from "@/state/store";
import { currentLayout } from "./layout";
import { lookPort } from "./onboardingLook";
import { pref, setPref, usePrefs } from "./prefs";

const patchSettings = vi.fn((p: Partial<Settings>) => Promise.resolve({ ...useStore.getState().settings!, ...p }));

vi.mock("@/state/store", async (real) => {
  const m = await real<typeof import("@/state/store")>();
  return { ...m, api: () => ({ patchSettings }) };
});

beforeEach(() => {
  // jsdom has no matchMedia; the Mac is in light mode here.
  vi.stubGlobal("matchMedia", () => ({ matches: false }));
  localStorage.clear();
  usePrefs.getState().load();
  patchSettings.mockClear();
  useStore.setState({ settings: { appearance: "system", language: "en" } as Settings });
});

describe("the presentation's look port", () => {
  it("shows a saved custom accent when the person reopens the presentation", () => {
    setPref("EarendelAccent", "custom");
    setPref("EarendelCustomAccent", "#123456");
    const port = lookPort();
    expect(port.accents.find((c) => c.id === "custom")?.color).toBe("#123456");
    port.preview({ accent: "graphite", theme: "light", layout: "focus" });
    port.restore();
    expect(port.current().accent).toBe("custom");
    expect(pref("EarendelCustomAccent")).toBe("#123456");
  });

  it("starts from the saved colour, light or dark and layout", () => {
    setPref("EarendelAccent", "sage");
    useStore.setState({ settings: { appearance: "light", language: "en" } as Settings });
    expect(lookPort().current()).toEqual({ accent: "sage", theme: "light", layout: "simple" });
  });

  it("lists every accent with its name in the person's language and its colour", () => {
    useStore.setState({ settings: { appearance: "light", language: "it" } as Settings });
    const accents = lookPort().accents;
    expect(accents.map((a) => a.id)).toEqual(["earendel", "indigo", "sage", "plum", "graphite", "orange", "coral", "raspberry", "gold"]);
    expect(accents.find((a) => a.id === "sage")).toEqual({ id: "sage", name: "Salvia", color: "#16794d" });
    expect(accents.find((a) => a.id === "coral")).toEqual({ id: "coral", name: "Corallo", color: "#c0392b" });
  });

  it("shows a look without telling the host, and Skip puts the saved one back", () => {
    setPref("EarendelAccent", "plum");
    const look = lookPort();
    look.preview({ accent: "indigo", theme: "dark", layout: "develop" });
    expect(pref("EarendelAccent")).toBe("indigo");
    expect(useStore.getState().settings?.appearance).toBe("dark");
    expect(currentLayout()).toBe("develop");
    look.preview({ accent: "sage", theme: "light", layout: "focus" });
    look.restore();
    expect(pref("EarendelAccent")).toBe("plum");
    expect(useStore.getState().settings?.appearance).toBe("system");
    expect(currentLayout()).toBe("simple");
    expect(patchSettings).not.toHaveBeenCalled();
  });

  it("saves light or dark on the host and keeps the colour and layout", async () => {
    const look = lookPort();
    look.preview({ accent: "graphite", theme: "light", layout: "develop" });
    await look.save({ accent: "graphite", theme: "dark", layout: "develop" });
    expect(patchSettings).toHaveBeenCalledWith({ appearance: "dark" });
    expect(pref("EarendelAccent")).toBe("graphite");
    expect(currentLayout()).toBe("develop");
    look.restore();
    expect(pref("EarendelAccent")).toBe("graphite");
  });
});
