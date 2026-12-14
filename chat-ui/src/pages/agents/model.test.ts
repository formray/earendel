import { describe, expect, it } from "vitest";
import { elapsed, metaLine, stopTarget } from "./model";

describe("agents model", () => {
  it("writes elapsed time as the native panel does", () => {
    expect(elapsed(8_400)).toBe("8 s");
    expect(elapsed(72_000)).toBe("1 min 12 s");
    expect(elapsed(3_780_000)).toBe("1 h 03 min");
  });

  it("stops a job or a chat answer through its chat, a helper alone", () => {
    const state = { jobs: [{ id: "j1", status: "working", chat_id: "c1", agents: [{ id: "a1", status: "working" }] }], chat: [{ id: "chat:c2", status: "working", chat_id: "c2" }] };
    expect(stopTarget("j1", state)).toEqual({ chat: "c1" });
    expect(stopTarget("chat:c2", state)).toEqual({ chat: "c2" });
    expect(stopTarget("a1", state)).toEqual({ helper: "a1" });
    expect(stopTarget("j1", { jobs: [{ id: "j1", status: "working", chat_id: "../x" }] })).toEqual({ helper: "j1" });
  });

  it("joins model, time and last step, leaving out what is missing", () => {
    expect(metaLine({ id: "a", status: "working", model_text: "Inkling 2 Mini", elapsed_ms: 9000, last_step: { text: "cargo test" } })).toBe("Inkling 2 Mini · 9 s · cargo test");
    expect(metaLine({ id: "a", status: "queued" })).toBe("0 s");
  });
});
