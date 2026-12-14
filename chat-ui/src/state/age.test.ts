import { describe, expect, it } from "vitest";
import { relativeAge } from "./age";

describe("a chat row's age (today's relativeAge)", () => {
  const now = Date.UTC(2026, 11, 4, 12, 0, 0);
  it("says now, minutes, hours and days, then the date", () => {
    expect(relativeAge(now - 20_000, now, "en")).toBe("now");
    expect(relativeAge(now - 300_000, now, "en")).toBe("5 min");
    expect(relativeAge(now - 3 * 3_600_000, now, "en")).toBe("3 h");
    expect(relativeAge(now - 2 * 86_400_000, now, "en")).toBe("2 d");
    expect(relativeAge(Date.UTC(2026, 10, 20, 12), now, "en")).toBe("20 Nov");
  });
  it("in Italian as today's app writes it", () => {
    expect(relativeAge(now - 20_000, now, "it")).toBe("ora");
    expect(relativeAge(now - 2 * 86_400_000, now, "it")).toBe("2 g");
    expect(relativeAge(Date.UTC(2026, 10, 20, 12), now, "it")).toBe("20 nov");
  });
  it("never goes negative for a clock a little ahead", () => {
    expect(relativeAge(now + 5_000, now, "en")).toBe("now");
  });
});
