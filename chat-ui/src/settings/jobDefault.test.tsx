import { cleanup, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { useStore } from "@/state/store";
import { ARC_DEFAULTS, type ArcSettings } from "./arc";
import { autoLabel, parseJobDefaults } from "./jobDefault";
import { Models } from "./pages/Models";

// Founder decision 2026-12-05 (S2's d595790c4): a job works at «medium» on Inkling 2 Mini and Qwen3.8. Settings names
// the engine's own job default (`GET /earendel/reasoning`, `job_default`), never a fixed string: a level is named and
// recommended, «Medium (recommended)» (Giuseppe, as 0.5.0's 55cf7e7f2); Gemma 4's off stays «Automatic (default: off)».

const level = (id: string, en: string, it: string) => ({ id, en, it, hint_en: "", hint_it: "" });
const REASONING = {
  models: {
    "qwen3.5:9b": { title: "Gemma 4 E4B", job_default: "spento", levels: [level("spento", "Off", "Spento"), level("acceso", "On", "Acceso")] },
    "qwen3.8:27b": { title: "Qwen3.8 27B", job_default: "medium", levels: [level("spento", "Off", "Spento"), level("low", "Low", "Basso"), level("medium", "Medium", "Medio")] },
    "qwen3.6:35b-coding": { title: "Inkling 2 Mini", job_default: "medium", levels: [level("spento", "Off", "Spento"), level("medium", "Medium", "Medio"), level("max", "Max", "Massimo")] },
    "other:7b": { title: "Other", job_default: "auto", levels: [level("spento", "Off", "Spento"), level("acceso", "On", "Acceso")] },
  },
};

describe("what Automatic means for a job", () => {
  it("is the engine's job default: a level named and recommended, off and on as Automatic's default", () => {
    const d = parseJobDefaults(REASONING);
    expect(autoLabel("en", d["qwen3.6:35b-coding"])).toBe("Medium (recommended)");
    expect(autoLabel("it", d["qwen3.8:27b"])).toBe("Medio (consigliato)");
    expect(autoLabel("en", d["qwen3.5:9b"])).toBe("Automatic (default: off)");
    expect(autoLabel("it", d["qwen3.5:9b"])).toBe("Automatico (predefinito: spento)");
  });

  it("stays plain when the engine sets none, names no model, or is an older engine", () => {
    const d = parseJobDefaults(REASONING);
    expect(autoLabel("en", d["other:7b"])).toBe("Automatic (default)");
    expect(autoLabel("en", d["unknown"])).toBe("Automatic (default)");
    expect(parseJobDefaults({ models: { "qwen3.8:27b": { title: "Qwen3.8 27B" } } })).toEqual({});
    expect(parseJobDefaults(undefined)).toEqual({});
  });

  it("uses the level's id when the row does not name it", () => {
    const d = parseJobDefaults({ models: { m: { job_default: "high", levels: [] } } });
    expect(autoLabel("en", d.m)).toBe("high (recommended)");
  });
});

const host = vi.hoisted(() => ({ reads: {} as Record<string, unknown> }));
vi.mock("./host", async (real) => ({
  ...(await real<typeof import("./host")>()),
  useHostRead: (path: string) => ({ data: host.reads[path] === undefined ? undefined : (host.reads[path] as never), missing: false, loading: false, reload: () => {} }),
}));
const arc = vi.hoisted(() => ({ data: undefined as ArcSettings | undefined }));
vi.mock("./pages/ArcGate", () => ({
  ArcGate: ({ children }: { children: (a: ArcSettings, save: () => Promise<null>) => unknown }) => children(arc.data!, async () => null),
}));

afterEach(cleanup);
beforeEach(() => {
  arc.data = { ...ARC_DEFAULTS, job_thinking: {} };
  useStore.setState({
    settings: { language: "en" },
    models: {
      default: "qwen3.5:9b",
      models: [
        { id: "qwen3.5:9b", name: "Gemma 4 E4B", slot: "light", cloud: false, reasoning: [] },
        { id: "qwen3.6:35b-coding", name: "Inkling 2 Mini", slot: "heavy", cloud: false, reasoning: [] },
      ],
    },
  } as never);
});

describe("Settings › Models › Subagents › How much Arc thinks while it works", () => {
  it("names Automatic from the engine's row for each model", async () => {
    host.reads = { "/reasoning": parseJobDefaults(REASONING) };
    render(<Models sub={2} title="Subagents" />);
    const heavy = screen.getByRole("combobox", { name: "Inkling 2 Mini" });
    expect(heavy.textContent).toContain("Medium (recommended)");
    expect(screen.getByRole("combobox", { name: "Gemma 4 E4B" }).textContent).toContain("Automatic (default: off)");
  });

  it("keeps plain Automatic while the engine has not answered", () => {
    host.reads = {};
    render(<Models sub={2} title="Subagents" />);
    expect(screen.getByRole("combobox", { name: "Inkling 2 Mini" }).textContent).toContain("Automatic (default)");
  });
});
