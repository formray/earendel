import { describe, expect, it } from "vitest";
import { closePage, goBack, goForward, visit } from "./history";

describe("browser history", () => {
  it("goes back and forward like a browser", () => {
    let h = visit(visit(visit(closePage(), "a"), "b"), "c");
    expect(h).toEqual({ url: "c", back: ["a", "b"], forward: [] });
    h = goBack(goBack(h));
    expect(h).toEqual({ url: "a", back: [], forward: ["b", "c"] });
    expect(goBack(h)).toBe(h);
    h = goForward(h);
    expect(h).toEqual({ url: "b", back: ["a"], forward: ["c"] });
    h = visit(h, "d");
    expect(h).toEqual({ url: "d", back: ["a", "b"], forward: [] });
    expect(visit(h, "d")).toBe(h);
  });
});
