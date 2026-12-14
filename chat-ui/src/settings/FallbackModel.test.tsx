import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { Fallback } from "./FallbackModel";

const host = vi.hoisted(() => ({ reads: {} as Record<string, unknown>, sent: [] as [string, string, unknown][], fail: false }));
vi.mock("./host", async (real) => ({
  ...(await real<typeof import("./host")>()),
  useHostRead: (path: string) => ({ data: host.reads[path], missing: false, loading: false, reload: () => {} }),
  hostSend: async (method: string, path: string, body?: unknown) => {
    host.sent.push([method, path, body]);
    return host.fail ? { ok: false, reason: "502", missing: false } : { ok: true, value: {} };
  },
}));

afterEach(cleanup);
beforeEach(() => {
  host.sent = [];
  host.fail = false;
  host.reads = { "/cloud": "qwen3.5:9b", "/reasoning": { "qwen3.5:9b": "Gemma 4 E4B", "qwen3.6:35b-coding": "Inkling 2 Mini" } };
});

describe("Models › Fallback", () => {
  it("marks the chosen slot and offers only the models the engine named", () => {
    render(<Fallback />);
    expect(screen.getByText("Fallback model")).toBeTruthy();
    expect((screen.getByRole("button", { name: "Use as fallback · Arc Medium" }) as HTMLButtonElement).disabled).toBe(true);
    expect((screen.getByRole("button", { name: "Use as fallback · Inkling 2 Mini" }) as HTMLButtonElement).disabled).toBe(false);
  });

  it("saves another slot, and keeps the old one when the engine does not answer", async () => {
    render(<Fallback />);
    await act(async () => fireEvent.click(screen.getByRole("button", { name: "Use as fallback · Inkling 2 Mini" })));
    expect(host.sent).toEqual([["POST", "/cloud/config", { fallback_model: "qwen3.6:35b-coding" }]]);
    expect(screen.getByRole("button", { name: "Use as fallback · Gemma 4 E4B" })).toBeTruthy();
    cleanup();
    host.fail = true;
    render(<Fallback />);
    await act(async () => fireEvent.click(screen.getByRole("button", { name: "Use as fallback · Inkling 2 Mini" })));
    expect(screen.getByText("The engine did not answer: the fallback stays the one from before.")).toBeTruthy();
    expect(screen.queryByRole("button", { name: "Use as fallback · Gemma 4 E4B" })).toBeNull();
  });
});
