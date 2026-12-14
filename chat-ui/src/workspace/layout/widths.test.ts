import { describe, expect, it } from "vitest";
import { covered, dragPanel, dragTerminal, fit, fitTerminal } from "./widths";

describe("pane widths", () => {
  it("keeps the saved widths when everything fits", () => {
    expect(fit(260, 400, 1400)).toEqual({ sidebar: 260, panel: 400 });
    expect(covered(260, 400, 1400)).toBe(0);
  });
  it("the panel gives way first, then the sidebar, neither below its minimum", () => {
    expect(fit(260, 400, 1000)).toEqual({ sidebar: 260, panel: 360 });
    expect(fit(300, 400, 900)).toEqual({ sidebar: 200, panel: 320 });
  });
  it("when even the minimums do not fit, the panel keeps its minimum and covers the chat", () => {
    expect(fit(260, 400, 800)).toEqual({ sidebar: 200, panel: 320 });
    expect(covered(260, 400, 800)).toBe(100);
    expect(covered(260, null, 800)).toBe(0);
  });
  it("a closed column takes nothing", () => {
    expect(fit(null, 400, 1000)).toEqual({ sidebar: 0, panel: 400 });
    expect(fit(260, null, 1000)).toEqual({ sidebar: 260, panel: 0 });
  });
  it("drags stop at the maximum and where the chat would get too narrow", () => {
    expect(dragPanel(2000, 260, 3000)).toBe(760);
    expect(dragPanel(700, 260, 1100)).toBe(460);
    expect(dragPanel(10, 260, 1100)).toBe(320);
  });
  it("the bottom terminal leaves the columns 420 and closes when even its minimum does not fit", () => {
    expect(fitTerminal(220, 900)).toBe(220);
    expect(fitTerminal(640, 700)).toBe(280);
    expect(fitTerminal(220, 500)).toBe(0);
    expect(dragTerminal(900, 1000)).toBe(580);
  });
});
