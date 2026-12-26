import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { Fallback } from "./FallbackModel";
import googleMark from "./model-icons/google.svg";
import thinkingMark from "./model-icons/initials-inkling.svg";

const host = vi.hoisted(() => ({ reads: {} as Record<string, unknown>, sent: [] as [string, string, unknown][], fail: false }));
vi.mock("./host", async (real) => ({
  ...(await real<typeof import("./host")>()),
  useHostRead: (path: string) => ({ data: host.reads[path], missing: false, loading: false, reload: () => {} }),
  hostSend: async (method: string, path: string, body?: unknown) => {
    host.sent.push([method, path, body]);
    return host.fail ? { ok: false, reason: "502", missing: false } : { ok: true, value: host.reads[path] ?? body };
  },
}));

afterEach(cleanup);
beforeEach(() => {
  host.sent = [];
  host.fail = false;
  host.reads = { "/cloud": "qwen3.5:9b", "/reasoning": { "qwen3.5:9b": "Gemma 4 E4B", "qwen3.6:35b-coding": "Inkling 2 Mini" } };
});

describe("Models › Fallback", () => {
  it("uses the resolved model for the logo, never the internal Qwen slot id", () => {
    render(<Fallback />);
    const list = screen.getByRole("list", { name: "On the Mac" });
    const [light, medium, heavy] = Array.from(list.querySelectorAll("li"));
    expect(light?.querySelector("img")?.getAttribute("src")).toBe(googleMark);
    expect(light?.getAttribute("aria-current")).toBe("true");
    expect(medium?.querySelector("img")).toBeNull();
    expect(heavy?.querySelector("img")?.getAttribute("src")).toBe(thinkingMark);
    expect(host.sent).toEqual([]);
  });

  it("marks the chosen slot and offers only the models the engine named", () => {
    render(<Fallback />);
    expect(screen.getByText("Fallback model")).toBeTruthy();
    expect((screen.getByRole("button", { name: "Use as fallback · Arc Medium" }) as HTMLButtonElement).disabled).toBe(true);
    expect((screen.getByRole("button", { name: "Use as fallback · Inkling 2 Mini" }) as HTMLButtonElement).disabled).toBe(false);
  });

  it("does not offer an unresolved slot as a fallback", () => {
    host.reads["/reasoning"] = { "qwen3.5:9b": "Gemma 4 E4B", "qwen3.8:27b": "" };
    render(<Fallback />);
    const empty = screen.getByRole<HTMLButtonElement>("button", { name: "Use as fallback · Arc Medium" });
    expect(empty.disabled).toBe(true);
    expect(screen.getAllByText("Not available")).toHaveLength(2);
  });

  it("does not mark a change the engine did not persist", async () => {
    host.reads["/cloud/config"] = { fallback_model: "qwen3.5:9b" };
    render(<Fallback />);
    await act(async () => fireEvent.click(screen.getByRole("button", { name: "Use as fallback · Inkling 2 Mini" })));
    expect(screen.getByText("Gemma 4 E4B").closest("li")?.getAttribute("aria-current")).toBe("true");
    expect(screen.getByRole("alert")).toBeTruthy();
  });

  it("recovers an unknown former fallback by choosing a known local model", async () => {
    host.reads["/cloud"] = undefined;
    render(<Fallback />);
    await act(async () => fireEvent.click(screen.getByRole("button", { name: "Use as fallback · Gemma 4 E4B" })));
    expect(host.sent).toEqual([["POST", "/cloud/config", { fallback_model: "qwen3.5:9b" }]]);
    expect(screen.getByText("Gemma 4 E4B").closest("li")?.getAttribute("aria-current")).toBe("true");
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
