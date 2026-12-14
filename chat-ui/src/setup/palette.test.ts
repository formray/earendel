import { readFileSync, readdirSync } from "node:fs";
import { join } from "node:path";
import { describe, expect, it } from "vitest";
import { SETUP_PALETTE, SETUP_VARS, setupColour } from "./palette";

const DIR = join(import.meta.dirname, ".");
const RAW = /#[0-9a-fA-F]{6}\b|#[0-9a-fA-F]{3}\b|rgba?\(\s*\d/g;

describe("the setup screen's palette", () => {
  it("names every colour the screen draws: no raw colour outside palette.ts", () => {
    const sources = readdirSync(DIR).filter((f) => /\.tsx?$/.test(f) && !f.includes(".test.") && f !== "palette.ts");
    const raw = sources.flatMap((f) => [...readFileSync(join(DIR, f), "utf8").matchAll(RAW)].map((m) => `${f}: ${m[0]}`));
    expect(raw).toEqual([]);
  });

  it("keeps the approved design's values, as CSS variables", () => {
    expect(SETUP_PALETTE.ice).toBe("#b1e0ec");
    expect(SETUP_PALETTE.night).toBe("#0a1424");
    expect((SETUP_VARS as Record<string, string>)["--setup-ice"]).toBe("#b1e0ec");
    expect(setupColour("failure")).toBe("var(--setup-failure)");
  });
});
