import { describe, expect, it } from "vitest";
import { drift, makeStars, orbMood, SAY_CAP_MS, sayingMs, settle, typed, wordDelay, words } from "./stage";

describe("the introduction's stage", () => {
  it("speaks a short line at a reading pace and a long one within the cap", () => {
    expect(sayingMs("Light, dark, or same as the Mac?")).toBe(7 * 70 + 300);
    const long = Array.from({ length: 60 }, () => "word").join(" ");
    expect(sayingMs(long)).toBe(SAY_CAP_MS);
    expect(wordDelay(59, 60)).toBeLessThan(SAY_CAP_MS);
    expect(wordDelay(3, 7)).toBe(210);
  });

  it("splits on any whitespace", () => {
    expect(words("  Hi,\nI’m   Arc. ")).toEqual(["Hi,", "I’m", "Arc."]);
  });

  it("speaks, then listens; thinks while saving", () => {
    expect(orbMood(true, false)).toBe("speaking");
    expect(orbMood(false, false)).toBe("listening");
    expect(orbMood(true, true)).toBe("thinking");
  });

  it("lifts with each key and falls back", () => {
    let level = 0;
    for (let i = 0; i < 10; i++) level = typed(level);
    expect(level).toBe(0.2);
    expect(settle(0.2, 0.45)).toBeCloseTo(0.2 / Math.E, 5);
  });
});

describe("the introduction's sky", () => {
  it("has about one star per 9000 pixels and drifts up, wrapping at the top", () => {
    const stars = makeStars(900, 1000, () => 0.5);
    expect(stars).toHaveLength(100);
    const first = stars[0]!;
    const s = { ...first, y: 0.01, v: 0.1 };
    drift(s, 1000, false);
    expect(s.y).toBe(1000);
    const still = { ...first };
    drift(still, 1000, true);
    expect(still.y).toBe(first.y);
  });
});
