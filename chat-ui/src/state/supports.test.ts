import { describe, expect, it } from "vitest";
import { atLeast, supports } from "./supports";

describe("supports", () => {
  it("compares protocol versions as numbers", () => {
    expect(atLeast("1.10.0", "1.5.0")).toBe(true);
    expect(atLeast("1.5.0", "1.5.0")).toBe(true);
    expect(atLeast("1.4.9", "1.5.0")).toBe(false);
    expect(atLeast(undefined, "1.0.0")).toBe(false);
  });

  it("knows from which version each route is in the contract", () => {
    expect(supports("1.5.0", "project_files")).toBe(true);
    expect(supports("1.4.0", "project_files")).toBe(false);
    for (const f of ["continue", "fork", "edit_answer", "feedback", "speak"] as const) {
      expect(supports("1.14.0", f)).toBe(true);
      expect(supports("1.13.0", f)).toBe(false);
    }
  });
});
