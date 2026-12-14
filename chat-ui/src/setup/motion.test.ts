import { describe, expect, it } from "vitest";
import { crossfades, motionStatus, pauseEnabled, pauseTitle, reduced, running, SKIES, stillMotion } from "./motion";

describe("the background (SetupCheck.background)", () => {
  it("has two skies, Nebulosa and Stardust, on the shader's variants 0 and 2 (Orbite is not one)", () => {
    expect(Object.values(SKIES).map((s) => s.title)).toEqual(["Nebula", "Stardust"]);
    expect(Object.values(SKIES).map((s) => s.variant)).toEqual([0, 2]);
  });

  it("moves, pauses, reduces and falls back as the native screen does", () => {
    let m = stillMotion();
    expect(running(m) && crossfades(m, true) && motionStatus(m) === "Animated background").toBe(true);
    expect(crossfades(m, false)).toBe(false);
    m = { ...m, paused: true };
    expect([running(m), pauseTitle(m), motionStatus(m)]).toEqual([false, "Resume background", "Background paused"]);
    expect(crossfades(m, true)).toBe(true);
    m = { ...m, paused: false, manualReduced: true };
    expect([running(m), crossfades(m, true), pauseEnabled(m), motionStatus(m)]).toEqual([false, false, false, "Reduced motion · still composition"]);
    m = stillMotion({ systemReduced: true });
    expect([reduced(m), running(m), crossfades(m, true)]).toEqual([true, false, false]);
    expect(running(stillMotion({ visible: false }))).toBe(false);
    m = stillMotion({ renderer: false });
    expect([running(m), pauseEnabled(m), motionStatus(m)]).toEqual([false, false, "Static fallback background · animation not available"]);
  });
});
