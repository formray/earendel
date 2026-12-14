import { describe, expect, it, vi } from "vitest";
import { ArcActivity, ArcKeepAwake, quitNeedsQuestion } from "./activity";

// Ported case by case from packaging/ArcActivityCheck.swift; the notices and the services' recovery
// are the shell's (session 7, core notices.rs and services.rs) and tested there.

describe("Arc's running work", () => {
  it("starts, ends some, finishes; a host lost for three reads releases", () => {
    const a = new ArcActivity();
    expect(a.observe(0)).toBeNull();
    expect(a.observe(1)).toBe("started");
    expect(a.busy).toBe(true);
    expect(a.observe(2)).toBeNull();
    expect(a.observe(1)).toBe("fewer");
    expect(a.observe(0)).toBe("finished");
    expect(a.busy).toBe(false);
    a.observe(1);
    expect(a.observe(null)).toBeNull();
    expect(a.observe(1)).toBeNull();
    expect(a.observe(null)).toBeNull();
    expect(a.observe(null)).toBeNull();
    expect(a.observe(null)).toBe("lost");
    expect(a.busy).toBe(false);
    expect(a.observe(null)).toBeNull();
    expect(a.observe(1)).toBe("started");
  });

  it("the quit asks while work runs, never on a relaunch", () => {
    expect(quitNeedsQuestion(1, false)).toBe(true);
    expect(quitNeedsQuestion(3, false)).toBe(true);
    expect(quitNeedsQuestion(0, false)).toBe(false);
    expect(quitNeedsQuestion(2, true)).toBe(false);
  });

  it("keeps the Mac awake while Arc works, when the person chose it", () => {
    const keepAwake = vi.fn();
    const on = new ArcKeepAwake({ keepAwake, wantsAwake: () => true });
    on.observe(1);
    on.observe(2);
    on.observe(0);
    expect(keepAwake.mock.calls).toEqual([[true], [false]]);
    const off = vi.fn();
    const no = new ArcKeepAwake({ keepAwake: off, wantsAwake: () => false });
    no.observe(1);
    no.observe(null);
    no.observe(null);
    no.observe(null);
    expect(off.mock.calls).toEqual([[false]]);
  });
});
