import { describe, expect, it } from "vitest";
import { canStart, canStop, freedText, parseVerification, refusalText, statusLine } from "./verification";

const run = {
  run_id: "a".repeat(32),
  state: "running",
  profile: "extended",
  total_cases: 45,
  active_case: "chat-short",
  active_repetition: 2,
  elapsed_ms: 42_900,
  cleanup_pending: false,
  cases: [{ id: "chat-hello", outcome: "pass", reason: null }],
};

describe("Diagnostics › Earendel check", () => {
  it("says where a run of this account stands, in both languages", () => {
    const v = parseVerification(run);
    expect(statusLine(v, "en")).toBe("Extended · running · 1/45 · case: chat-short · repetition 2 · 42 s");
    expect(statusLine(v, "it")).toBe("Esteso · in corso · 1/45 · caso: chat-short · ripetizione 2 · 42 s");
    expect(v.cases).toEqual([{ id: "chat-hello", outcome: "pass", reason: "" }]);
  });

  it("offers Start and Stop by the runner's state", () => {
    expect([canStart(parseVerification({ state: "idle" })), canStop(parseVerification({ state: "idle" }))]).toEqual([true, false]);
    expect([canStart(parseVerification(run)), canStop(parseVerification(run))]).toEqual([false, true]);
    const cleaning = parseVerification({ ...run, state: "cancelled", cleanup_pending: true });
    expect([canStart(cleaning), canStop(cleaning)]).toEqual([false, true]);
    // Another account's run: nothing to start or stop from here.
    expect([canStart(parseVerification({ state: "busy" })), canStop(parseVerification({ state: "busy" }))]).toEqual([false, false]);
  });

  it("gives the reason a start was refused, the engine's own for memory", () => {
    expect(refusalText({ reason: "runtime_busy" }, "en")).toBe("Check not started: the runtime is busy.");
    expect(refusalText({ reason: "memory_unavailable", detail: "libera adesso 1,2 GB, ne servono 2,1" }, "it")).toBe("Verifica non avviata: libera adesso 1,2 GB, ne servono 2,1.");
    expect(refusalText({ reason: "memory_unavailable", detail: "" }, "en")).toBe("Check not started: not enough memory.");
    expect(refusalText({}, "en")).toBe("Check not started: backend not available.");
  });

  it("uses the same macOS units as This Mac for a 10 GB engine receipt in both windows", () => {
    const receipt = { unloaded: ["Arc Light"], not_unloaded: [], freed_gb: 10 };
    expect(freedText(receipt, "it", "library")).toEqual({ text: "Liberati 9,3 GB. I file sono ancora sul disco.", again: false });
    expect(freedText(receipt, "it").text).toBe("Liberati 9,3 GB: Arc Light. Puoi avviare la verifica.");
    expect(freedText({ ...receipt, not_unloaded: ["Arc Heavy"] }, "en", "library")).toEqual({
      text: "Freed 9.3 GB. Some models could not be unloaded.", again: true,
    });
    expect(freedText(null, "en", "library")).toEqual({ text: "Could not confirm the change. Refresh memory usage.", again: true });
  });

  it("says what Free memory did, and keeps the button when the engine refused a level", () => {
    expect(freedText({ unloaded: ["Arc Light", "Arc Heavy"], freed_gb: 31.4 }, "it")).toEqual({ text: "Liberati 29,2 GB: Arc Light, Arc Heavy. Puoi avviare la verifica.", again: false });
    expect(freedText({ unloaded: ["Arc Heavy"], not_unloaded: ["Arc Light"], freed_gb: 25.4 }, "en")).toEqual({
      text: "Freed 23.7 GB: Arc Heavy. The engine did not unload Arc Light: try again; if it happens again, restart Earendel.",
      again: true,
    });
    expect(freedText({ unloaded: [], not_unloaded: ["Documenti"], freed_gb: 0 }, "en").text).toBe("Memory not freed: the engine did not unload Documents. Try again; if it happens again, restart Earendel.");
    expect(freedText({ unloaded: [], freed_gb: 0 }, "en")).toEqual({ text: "No idle model to unload from memory: close some apps and try again.", again: true });
  });

  it("names a report restored after a restart, and a check the restart stopped (S2 V.2)", () => {
    const cut = parseVerification({ ...run, state: "cancelled", stop_reason: "host_restarted", restored: true });
    expect(cut.restored).toBe(true);
    expect(statusLine(cut, "en")).toBe("Extended · stopped: Earendel restarted during the check · 1/45 · case: chat-short · repetition 2 · 42 s");
    expect(parseVerification({ ...run, state: "finished" }).restored).toBe(false);
  });
});
