import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { Settings } from "@/contract";
import { useStore } from "@/state/store";
import { Chat } from "./Chat";

const host = vi.hoisted(() => ({ patches: [] as unknown[], refuse: false }));
vi.mock("@/state/store", async (real) => {
  const mod = await real<typeof import("@/state/store")>();
  return {
    ...mod,
    api: () => ({
      patchSettings: async (p: Record<string, unknown>) => {
        host.patches.push(p);
        if (host.refuse) throw new Error("refused");
        return { ...mod.useStore.getState().settings, ...p };
      },
    }),
  };
});

const base = { language: "en", appearance: "dark", tool_calls: "technical", voice: {}, web_search_default: false, person: {}, onboarding_seen: true } as unknown as Settings;
const withDefaults = (params: object, system_prompt?: string) => useStore.setState({ settings: { ...base, params, ...(system_prompt === undefined ? {} : { system_prompt }) } as Settings });

beforeEach(() => {
  host.patches = [];
  host.refuse = false;
});
afterEach(cleanup);

describe("Chat › System prompt", () => {
  it("saves the prompt when the field is left, and an emptied prompt as none", async () => {
    withDefaults({ temperature: 0.5 });
    render(<Chat sub={2} title="System prompt" />);
    const field = screen.getByRole("textbox", { name: "System prompt" });
    expect(field.getAttribute("placeholder")).toBe("Enter system prompt here");
    fireEvent.change(field, { target: { value: "Answer in haiku." } });
    await act(async () => fireEvent.blur(field));
    fireEvent.change(field, { target: { value: "" } });
    await act(async () => fireEvent.blur(field));
    expect(host.patches).toEqual([{ system_prompt: "Answer in haiku." }, { system_prompt: null }]);
    expect((useStore.getState().settings as Settings & { params: object }).params).toEqual({ temperature: 0.5 });
  });

  it("shows the prompt the host keeps", () => {
    withDefaults({}, "Be brief.");
    render(<Chat sub={2} title="System prompt" />);
    expect((screen.getByRole("textbox", { name: "System prompt" }) as HTMLTextAreaElement).value).toBe("Be brief.");
  });

  it("says so, and changes nothing, on a host without the field", () => {
    useStore.setState({ settings: base });
    render(<Chat sub={2} title="System prompt" />);
    expect(screen.getByRole("status").textContent).toContain("does not keep these defaults yet");
    expect(screen.queryByRole("textbox")).toBeNull();
  });
});

describe("Chat › Advanced parameters", () => {
  it("lists today's parameters in today's order, each on Default", () => {
    withDefaults({});
    render(<Chat sub={3} title="Advanced parameters" />);
    const names = screen.getAllByRole("radiogroup").map((g) => g.getAttribute("aria-label")!.replace(": default or custom", ""));
    expect(names).toEqual(["Seed", "Stop Sequence", "Temperature", "max_tokens", "top_k", "top_p", "min_p", "frequency_penalty", "presence_penalty", "mirostat", "mirostat_eta", "mirostat_tau", "repeat_last_n", "repeat_penalty"]);
    for (const g of screen.getAllByRole("radiogroup")) expect(g.querySelector('[aria-checked="true"]')!.textContent).toBe("Default");
  });

  it("Custom starts from today's value and Default leaves the key out", async () => {
    withDefaults({ seed: 7 });
    render(<Chat sub={3} title="Advanced parameters" />);
    const custom = (name: string) => screen.getByRole("radiogroup", { name: `${name}: default or custom` }).querySelectorAll("button")[1]!;
    const dflt = (name: string) => screen.getByRole("radiogroup", { name: `${name}: default or custom` }).querySelectorAll("button")[0]!;
    await act(async () => fireEvent.click(custom("Temperature")));
    await act(async () => fireEvent.click(custom("max_tokens")));
    await act(async () => fireEvent.click(dflt("Seed")));
    expect(host.patches).toEqual([{ params: { seed: 7, temperature: 0.8 } }, { params: { seed: 7, temperature: 0.8, num_predict: 128 } }, { params: { temperature: 0.8, num_predict: 128 } }]);
    expect(screen.getByRole("slider", { name: "Temperature" }).getAttribute("max")).toBe("2");
  });

  it("keeps a parameter set outside the page (typical_p) when another changes", async () => {
    withDefaults({ typical_p: 0.7 });
    render(<Chat sub={3} title="Advanced parameters" />);
    const custom = screen.getByRole("radiogroup", { name: "Temperature: default or custom" }).querySelectorAll("button")[1]!;
    await act(async () => fireEvent.click(custom));
    expect(host.patches).toEqual([{ params: { temperature: 0.8, typical_p: 0.7 } }]);
  });

  it("saves a slider on release, rounded to its step, and an integer whole", async () => {
    withDefaults({ temperature: 0.8, top_k: 40 });
    render(<Chat sub={3} title="Advanced parameters" />);
    const slider = screen.getByRole("slider", { name: "Temperature" });
    fireEvent.change(slider, { target: { value: "1.15" } });
    fireEvent.change(slider, { target: { value: "1.2" } });
    expect(host.patches).toEqual([]);
    await act(async () => fireEvent.pointerUp(slider));
    const topK = screen.getByRole("spinbutton", { name: "top_k" });
    fireEvent.change(topK, { target: { value: "40.6" } });
    await act(async () => fireEvent.blur(topK));
    expect(host.patches).toEqual([{ params: { temperature: 1.2, top_k: 40 } }, { params: { temperature: 1.2, top_k: 41 } }]);
  });

  it("keeps the stop sequences as a list, typed with commas", async () => {
    withDefaults({ stop: ["</s>"] });
    render(<Chat sub={3} title="Advanced parameters" />);
    const field = screen.getByRole("textbox", { name: "Stop Sequence" });
    expect((field as HTMLInputElement).value).toBe("</s>");
    fireEvent.change(field, { target: { value: "</s>,,User:" } });
    await act(async () => fireEvent.blur(field));
    expect(host.patches).toEqual([{ params: { stop: ["</s>", "User:"] } }]);
  });

  it("puts the value back when the host refuses it", async () => {
    withDefaults({ temperature: 0.8 });
    host.refuse = true;
    render(<Chat sub={3} title="Advanced parameters" />);
    const number = screen.getByRole("spinbutton", { name: "Temperature" });
    fireEvent.change(number, { target: { value: "1.5" } });
    await act(async () => fireEvent.blur(number));
    expect((useStore.getState().settings as Settings & { params: object }).params).toEqual({ temperature: 0.8 });
    expect((screen.getByRole("spinbutton", { name: "Temperature" }) as HTMLInputElement).value).toBe("0.8");
  });
});
