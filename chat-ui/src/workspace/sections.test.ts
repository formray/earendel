import { describe, expect, it } from "vitest";
import { it as italian } from "@/i18n/it";
import { SECTION_META } from "./sections";

describe("section titles", () => {
  it("every tab title has its Italian", () => {
    expect(Object.values(SECTION_META).map((m) => m.title).filter((title) => !(title in italian))).toEqual([]);
  });
});
