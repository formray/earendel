import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { EarendelCheck } from "./EarendelCheck";
import { parseVerification } from "./verification";
import { pick } from "./pickInTest";
import { windowId } from "@/state/windowId";

type Sent = [string, string, unknown, Record<string, string> | undefined];
const host = vi.hoisted(() => ({
  data: undefined as ReturnType<typeof parseVerification> | undefined,
  missing: false,
  sent: [] as Sent[],
  answers: new Map<string, { ok: boolean; value?: unknown; answer?: Record<string, unknown> }>(),
  reload: vi.fn(),
}));
vi.mock("./host", async (real) => ({
  ...(await real<typeof import("./host")>()),
  useHostRead: () => ({ data: host.data, missing: host.missing, loading: false, reload: host.reload }),
  hostSend: async (method: string, path: string, body?: unknown, headers?: Record<string, string>) => {
    host.sent.push([method, path, body, headers]);
    const a = host.answers.get(path) ?? { ok: true, value: {} };
    return a.ok ? { ok: true, value: a.value } : { ok: false, reason: "refused", missing: false, answer: a.answer ?? {} };
  },
}));

const running = { run_id: "b".repeat(32), state: "running", profile: "quick", total_cases: 15, active_case: "chat-short", active_repetition: 1, elapsed_ms: 3000, cases: [{ id: "chat-hello", outcome: "pass", reason: "" }] };

afterEach(cleanup);
beforeEach(() => {
  host.sent = [];
  host.answers.clear();
  host.missing = false;
  host.data = parseVerification({ state: "idle" });
  sessionStorage.clear();
  sessionStorage.setItem("EarendelCheckWindow", "tab-1");
  delete (window as { earendelShell?: unknown }).earendelShell;
});

const click = (name: string) => act(async () => fireEvent.click(screen.getByRole("button", { name })));

describe("Diagnostics › Earendel check", () => {
  it("starts the chosen profile from this window", async () => {
    render(<EarendelCheck />);
    await pick("Check profile", /^Extended/);
    await click("Start check");
    const [method, path, body, headers] = host.sent[0]!;
    expect([method, path, body]).toEqual(["POST", "/verification/start", { profile: "extended" }]);
    // The same identity the composer's typing pings send, so the host stops the check this window started.
    expect(headers?.["X-Earendel-Window"]).toBe(windowId());
    expect(host.reload).toHaveBeenCalled();
  });

  it("after a memory refusal says the engine's reason and frees memory", async () => {
    host.answers.set("/verification/start", { ok: false, answer: { reason: "memory_unavailable", detail: "free 1.2 GB now, 2.1 are needed" } });
    const freeMemory = vi.fn(async () => ({ status: 200, answer: { unloaded: ["Arc Light"], freed_gb: 6 } }));
    (window as { earendelShell?: unknown }).earendelShell = { freeMemory };
    render(<EarendelCheck />);
    expect(screen.queryByRole("button", { name: "Free memory" })).toBeNull();
    await click("Start check");
    expect(screen.getByText("Check not started: free 1.2 GB now, 2.1 are needed.")).toBeTruthy();
    await click("Free memory");
    expect(freeMemory).toHaveBeenCalledOnce();
    expect(screen.getByText("Freed 5.6 GB: Arc Light. You can start the check.")).toBeTruthy();
    expect(screen.queryByRole("button", { name: "Free memory" })).toBeNull();
  });

  it("follows a running check and stops it", async () => {
    host.data = parseVerification(running);
    host.answers.set("/verification/stop", { ok: false });
    render(<EarendelCheck />);
    expect(screen.getByText("Quick · running · 1/15 · case: chat-short · repetition 1 · 3 s")).toBeTruthy();
    expect(screen.getByRole("list", { name: "Results per case" }).textContent).toBe("chat-hello: pass");
    expect(screen.queryByRole("button", { name: "Start check" })).toBeNull();
    await click("Stop");
    expect(host.sent[0]!.slice(0, 2)).toEqual(["POST", "/verification/stop"]);
    expect(screen.getByText("Stop not confirmed. The partial report is still available.")).toBeTruthy();
  });

  it("opens and exports the report through the app, and says where it went", async () => {
    host.data = parseVerification({ ...running, state: "finished" });
    const shell = { openVerificationReport: vi.fn(async () => true), exportVerification: vi.fn(async () => ({ ok: true, path: "/Users/me/check.zip" })) };
    (window as { earendelShell?: unknown }).earendelShell = shell;
    render(<EarendelCheck />);
    await click("Show report");
    await click("Export report…");
    expect(shell.openVerificationReport).toHaveBeenCalledWith("b".repeat(32));
    expect(shell.exportVerification).toHaveBeenCalledWith("b".repeat(32));
    expect(screen.getByText("Report exported. Local archive saved. You can inspect it before sharing.")).toBeTruthy();
  });

  it("says when a run has no report to show, and when the export failed", async () => {
    host.data = parseVerification({ ...running, state: "finished" });
    (window as { earendelShell?: unknown }).earendelShell = { openVerificationReport: vi.fn(async () => false), exportVerification: vi.fn(async () => ({ ok: false, path: "/x" })) };
    render(<EarendelCheck />);
    await click("Show report");
    expect(screen.getByText("This run has no report to show yet.")).toBeTruthy();
    await click("Export report…");
    expect(screen.getByText("Export failed. Choose a writable folder and try again.")).toBeTruthy();
  });

  it("shows the last check saved on this Mac after a restart as its last check", () => {
    host.data = parseVerification({ ...running, state: "cancelled", stop_reason: "host_restarted", restored: true });
    render(<EarendelCheck />);
    expect(screen.getByText("Last check on this Mac")).toBeTruthy();
    expect(screen.getByRole("button", { name: "Start check" })).toBeTruthy();
  });

  it("says plainly when the host does not let this window use the check", () => {
    host.missing = true;
    render(<EarendelCheck />);
    expect(screen.getByText("Earendel check: not reachable from this window yet")).toBeTruthy();
    expect(screen.queryByRole("button", { name: "Start check" })).toBeNull();
  });
});
