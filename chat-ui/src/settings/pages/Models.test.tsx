import { act, cleanup, render, renderHook, screen } from "@testing-library/react";
import { Tooltip } from "radix-ui";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { optionsOf, pick } from "../pickInTest";
import type { ModelList } from "@/contract";
import { useStore } from "@/state/store";
import { Models, useListedModels } from "./Models";

const host = vi.hoisted(() => ({ jobs: {} as Record<string, string>, limits: {} as Record<string, unknown>, changes: [] as unknown[], fail: false }));
vi.mock("@/state/store", async (real) => ({
  ...(await real<typeof import("@/state/store")>()),
  api: () => ({
    request: async (method: string, path: string, body?: { job_thinking?: Record<string, string> }) => {
      if (method === "PATCH" && body) {
        host.changes.push([path, body]);
        if (host.fail) throw new Error("Offline");
        if (body.job_thinking) host.jobs = body.job_thinking;
        else Object.assign(host.limits, body);
      }
      return { job_thinking: host.jobs, ...host.limits };
    },
  }),
}));
vi.mock("../host", async (real) => ({
  ...(await real<typeof import("../host")>()),
  useHostRead: (_path: string, parse: (reply: unknown) => unknown) => ({
    data: parse({ models: { heavy: { job_default: "medium", levels: [{ id: "medium", en: "Medium", it: "Medio" }] } } }),
  }),
}));

afterEach(cleanup);
beforeEach(() => {
  host.jobs = {};
  host.limits = {};
  host.changes = [];
  host.fail = false;
});

describe("job reasoning by model", () => {
  const local = (id: string, name: string, ...efforts: string[]) => ({
    id, name, slot: id, available: true, cloud: false, vision: false, reasoning: efforts.map((level) => ({ id: level, name: level })),
  });
  const muse = local("heavy", "Muse Glimmer 1.5 30B", "low", "medium", "high", "xhigh");
  async function show() {
    const models = [muse, local("light", "Gemma", "spento", "acceso"), local("medium", "Inkling", "spento", "low", "medium", "high", "max")];
    useStore.setState({ models: { models, default: muse.id } });
    render(<Models sub={2} title="Jobs" />, { wrapper: Tooltip.Provider });
    await act(async () => {});
  }

  it("offers search destinations for each subagent setting", async () => {
    await show();
    for (const [label, id] of [["Subagents in parallel", "maxHelpers"], ["Maximum steps of a subagent", "helperTurns"], ["How much a subagent thinks", "helperEffort"], [muse.name, "jobThinking"]]) {
      expect(screen.getByRole("combobox", { name: label }).closest("[data-setting]")?.getAttribute("data-setting")).toBe(id);
    }
  });

  it("saves each limit separately and does not lose the previous choices", async () => {
    await show();
    expect(await optionsOf("Subagents in parallel")).toEqual(["1", "2", "3", "4"]);
    expect(await optionsOf("Maximum steps of a subagent")).toEqual(Array.from({ length: 19 }, (_, i) => String(4 + i * 2)));
    expect(await optionsOf("How much a subagent thinks")).toEqual(["Off: answers at once", "Normal", "Deep: thinks more"]);
    await pick("Subagents in parallel", "2");
    await pick("Maximum steps of a subagent", "40");
    await pick("How much a subagent thinks", "Deep: thinks more");
    expect(host.changes).toEqual([
      ["/arc-settings", { max_helpers: 2 }],
      ["/arc-settings", { helper_turns: 40 }],
      ["/arc-settings", { helper_effort: "deep" }],
    ]);
    expect(screen.getByRole("combobox", { name: "Subagents in parallel" }).textContent).toBe("2");
    expect(screen.getByRole("combobox", { name: "Maximum steps of a subagent" }).textContent).toBe("40");
    expect(screen.getByText("Applies from the next job.")).toBeTruthy();
  });

  it("rolls back a refused subagent change and announces the failure", async () => {
    host.fail = true;
    await show();
    await pick("Subagents in parallel", "1");
    expect(screen.getByRole("combobox", { name: "Subagents in parallel" }).textContent).toBe("4");
    expect(screen.getByRole("alert").textContent).toBe("Offline");
  });

  it("offers only required efforts, sends named levels with the job prefix and restores Automatic", async () => {
    host.jobs = { light: "spento", heavy: "spento" };
    await show();
    expect(await optionsOf(muse.name)).toEqual(["Medium (recommended)", "Low", "Medium", "High", "Extra high"]);
    expect(screen.getByRole("combobox", { name: muse.name }).textContent).toBe("Low");
    await pick(muse.name, "Extra high");
    expect(host.jobs).toEqual({ light: "spento", heavy: "effort:xhigh" });
    await pick(muse.name, "Medium (recommended)");
    expect(host.jobs).toEqual({ light: "spento" });
  });

  it("keeps switches for switch models and saved named efforts for optional reasoning", async () => {
    host.jobs = { medium: "effort:high" };
    await show();
    expect(await optionsOf("Gemma")).toEqual(["Automatic (default)", "Off: answers at once", "On: reasons as much as it needs"]);
    expect(await optionsOf("Inkling")).toEqual(["Automatic (default)", "Off: answers at once", "Low", "Medium", "High", "Max"]);
    expect(screen.getByRole("combobox", { name: "Inkling" }).textContent).toBe("High");
    await pick("Gemma", "Off: answers at once");
    expect(host.jobs).toEqual({ medium: "effort:high", light: "spento" });
  });
});

describe("Settings › Models › the listed models", () => {
  it("before the engine lists any, read the same empty list each time (no uncached-snapshot warning)", () => {
    useStore.setState({ models: undefined });
    const { result, rerender } = renderHook(() => useListedModels());
    const first = result.current;
    rerender();
    expect(result.current).toEqual([]);
    expect(result.current).toBe(first);
  });

  it("are the chat API's list once it comes", () => {
    const listed = { default: "light", models: [{ id: "light" }] } as unknown as ModelList;
    useStore.setState({ models: listed } as never);
    const { result } = renderHook(() => useListedModels());
    expect(result.current).toBe(listed.models);
  });
});
