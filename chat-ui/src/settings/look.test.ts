import { afterEach, describe, expect, it } from "vitest";
import { ACCENTS, BRAND_ACCENTS, contrast, hex, lookVars, RECOMMENDED_BRAND, resolveAccent, setBrandAccent, THEMES } from "./look";

const base = { theme: "earendel", accent: "earendel", font: "system", scale: 100, chatText: 100, lineSpacing: "normal", codeFont: "sfMono", codeSize: 14 } as const;

describe("look", () => {
  afterEach(() => setBrandAccent(RECOMMENDED_BRAND));
  it("measures contrast as WCAG does", () => {
    expect(contrast(0x000000, 0xffffff)).toBeCloseTo(21, 0);
    expect(contrast(0xffffff, 0xffffff)).toBe(1);
  });

  it("uses Earendel's own accent and Night fill on its theme (the accent before 2026-12-05, «today» in the preview)", () => {
    setBrandAccent("today");
    expect(resolveAccent("earendel", "earendel", false)).toEqual({ accent: 0x1f5f7a, fill: 0x081321, onFill: 0xf2f5f7 });
    expect(resolveAccent("earendel", "plum", true).accent).toBe(0xd596f5); // the vivid Plum (2026-12-05)
  });

  it("gives the «Earendel» accent the recommended brand candidate, each candidate switchable and AA as text and under its fill", () => {
    expect(RECOMMENDED_BRAND).toBe("amber");
    expect(resolveAccent("earendel", "earendel", false)).toEqual({ accent: 0x9a5800, fill: 0xf2a516, onFill: 0x081321 });
    setBrandAccent("not-a-candidate");
    expect(resolveAccent("earendel", "earendel", true).accent).toBe(0xf8b93a);
    for (const b of Object.keys(BRAND_ACCENTS)) {
      setBrandAccent(b);
      for (const dark of [false, true]) {
        const t = THEMES.earendel[dark ? "dark" : "light"];
        const a = resolveAccent("earendel", "earendel", dark);
        expect([t.page, t.side, t.panel, t.card].every((s) => contrast(a.accent, s) >= 4.5), `${b} ${dark}`).toBe(true);
        expect(contrast(a.fill, a.onFill), `${b} ${dark} fill`).toBeGreaterThanOrEqual(4.5);
      }
    }
    // Another theme keeps its own accent for «Earendel», whichever candidate.
    expect(resolveAccent("nord", "earendel", false).accent).toBe(THEMES.nord.light.accent);
  });

  it("keeps a chosen accent only when it is readable on every surface of the theme", () => {
    // Every theme, light and dark: either Indigo reads on all four surfaces, or the theme keeps its own.
    for (const theme of Object.keys(THEMES) as (keyof typeof THEMES)[]) {
      for (const dark of [false, true]) {
        const t = THEMES[theme][dark ? "dark" : "light"];
        const { accent } = resolveAccent(theme, "indigo", dark);
        const readable = [t.page, t.side, t.panel, t.card].every((s) => contrast(accent, s) >= 4.5);
        expect(readable || accent === t.accent, `${theme} ${dark}`).toBe(true);
      }
    }
  });

  it("makes every accent readable on the Earendel theme, as text and as a filled button, light and dark", () => {
    for (const id of Object.keys(ACCENTS) as (keyof typeof ACCENTS)[]) {
      if (id === "earendel") continue;
      for (const dark of [false, true]) {
        const t = THEMES.earendel[dark ? "dark" : "light"];
        const a = resolveAccent("earendel", id, dark);
        expect(a.accent, `${id} ${dark} kept`).toBe(dark ? ACCENTS[id].dark : ACCENTS[id].light);
        for (const s of [t.page, t.side, t.panel, t.card]) expect(contrast(a.accent, s), `${id} ${dark}`).toBeGreaterThanOrEqual(4.5);
        expect(contrast(a.fill, a.onFill), `${id} ${dark} fill`).toBeGreaterThanOrEqual(4.5);
      }
    }
  });

  it("gives 6a's tokens and the type variables", () => {
    setBrandAccent("today");
    const v = lookVars(base, false);
    expect(v["--bg"]).toBe("#ffffff");
    expect(v["--ink"]).toBe(hex(0x081321));
    expect(v["--accent"]).toBe("#1f5f7a");
    expect(v["--code-size"]).toBe("14px");
    expect(lookVars({ ...base, theme: "nord", lineSpacing: "airy" }, true)["--bg"]).toBe("#2e3440");
    expect(lookVars({ ...base, lineSpacing: "airy" }, true)["--chat-line-height"]).toBe("1.8");
  });
});
