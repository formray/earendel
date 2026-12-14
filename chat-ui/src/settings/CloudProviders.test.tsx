import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { parseCloud } from "./cloud";
import { CloudProviders } from "./CloudProviders";
import { pick } from "./pickInTest";
import { pref, usePrefs } from "./prefs";

const host = vi.hoisted(() => ({ data: undefined as ReturnType<typeof parseCloud> | undefined, sent: [] as [string, string, unknown][], answers: new Map<string, unknown>(), reload: vi.fn() }));
vi.mock("./host", async (real) => ({
  ...(await real<typeof import("./host")>()),
  useHostRead: () => ({ data: host.data, missing: false, loading: false, reload: host.reload }),
  hostSend: async (method: string, path: string, body?: unknown) => {
    host.sent.push([method, path, body]);
    const a = host.answers.get(path);
    return a instanceof Error ? { ok: false, reason: a.message, missing: false } : { ok: true, value: a ?? state };
  },
}));

const state = {
  enabled: true,
  daily_budget_usd: 2,
  today: { spent_usd: 0.5, calls: 3 },
  chatgpt: { state: "disconnected" },
  providers: {
    anthropic: { label: "Anthropic", enabled: false, has_key: false, models: [] },
    openai: { label: "OpenAI", enabled: true, has_key: true, models: [{ id: "gpt-5.2", label: "GPT-5.2", input_per_mtok: 1.25, output_per_mtok: 10 }] },
    xai: { label: "xAI", has_key: false, models: [] },
    custom: { label: "Endpoint", has_key: false, base_url: "", models: [] },
  },
};

afterEach(cleanup);
beforeEach(() => {
  host.sent = [];
  host.answers.clear();
  host.data = parseCloud(state)!;
});

const click = (name: string) => act(async () => fireEvent.click(screen.getByRole("button", { name })));

describe("Models › Cloud providers", () => {
  it("turns the cloud off and says so once, in the row's own description (CloudSettingsView.swift `say`)", async () => {
    render(<CloudProviders />);
    host.answers.set("/cloud/config", { ...state, enabled: false });
    await act(async () => fireEvent.click(screen.getByRole("switch", { name: "Use cloud models" })));
    expect(host.sent).toEqual([["POST", "/cloud/config", { enabled: false }]]);
    expect(screen.getAllByText("Off: everything stays on the Mac until you turn them on.")).toHaveLength(1);
  });

  it("saves a budget of one's own, and refuses one out of range", async () => {
    render(<CloudProviders />);
    await pick("Daily budget", "Other…");
    const field = screen.getByRole("textbox", { name: "Daily budget in dollars" });
    fireEvent.change(field, { target: { value: "900" } });
    await click("Save");
    expect(screen.getByText("Write a budget from 0 to 500 dollars, for example 2 or 2.50.")).toBeTruthy();
    fireEvent.change(field, { target: { value: "2,5" } });
    await click("Save");
    expect(host.sent).toEqual([["POST", "/cloud/config", { daily_budget_usd: 2.5 }]]);
  });

  it("saves a key for a provider not set up, from its card", async () => {
    render(<CloudProviders />);
    expect(screen.getAllByText("No key").length).toBe(2);
    fireEvent.click(screen.getAllByRole("button", { name: "Connect" })[0]!);
    fireEvent.change(screen.getByLabelText("Anthropic API key"), { target: { value: " sk-ant-test " } });
    await click("Save key");
    expect(host.sent).toEqual([["POST", "/cloud/key", { provider: "anthropic", key: "sk-ant-test" }]]);
  });

  it("asks which models a key can use and saves the suggested ones the first time", async () => {
    host.answers.set("/cloud/connect", { models: [{ id: "gpt-5.2", label: "GPT-5.2", input_per_mtok: 1.25, output_per_mtok: 10, default: true }, { id: "gpt-5-mini", label: "GPT-5 mini", input_per_mtok: 0.25, output_per_mtok: 2 }] });
    render(<CloudProviders />);
    fireEvent.click(screen.getByRole("button", { name: "Open OpenAI" }));
    await click("Refresh");
    expect(host.sent).toEqual([
      ["POST", "/cloud/connect", { provider: "openai" }],
      ["POST", "/cloud/config", { openai: { enabled: true, models: [{ id: "gpt-5.2", label: "GPT-5.2" }] } }],
    ]);
    expect(screen.getByText("2 models for your key. Turn on the ones you want in the chat’s model picker.")).toBeTruthy();
  });

  it("asks before removing a saved key", async () => {
    render(<CloudProviders />);
    fireEvent.click(screen.getByRole("button", { name: "Open OpenAI" }));
    fireEvent.click(screen.getByRole("button", { name: "Edit" }));
    fireEvent.click(screen.getByRole("button", { name: "Remove" }));
    expect(host.sent).toEqual([]);
    await click("Remove the key");
    expect(host.sent).toEqual([["POST", "/cloud/key", { provider: "openai", remove: true }]]);
  });

  it("signs in to ChatGPT through the engine", async () => {
    render(<CloudProviders />);
    await act(async () => fireEvent.click(screen.getAllByRole("button", { name: "Continue with ChatGPT" })[0]!));
    expect(host.sent).toEqual([["POST", "/cloud/chatgpt/connect", undefined]]);
  });

  it("says once that a ChatGPT plan is used, and remembers it among the person's choices (EarendelChatGPTPlanWelcomed)", async () => {
    localStorage.clear();
    usePrefs.getState().load();
    host.data = parseCloud({ ...state, chatgpt: { state: "connecting" } })!;
    const { rerender } = render(<CloudProviders />);
    host.data = parseCloud({ ...state, chatgpt: { state: "connected", email: "a@b.c" } })!;
    rerender(<CloudProviders />);
    await click("Got it");
    expect(screen.queryByText("You are using your ChatGPT plan")).toBeNull();
    expect(pref("EarendelChatGPTPlanWelcomed")).toBe(true);
    host.data = parseCloud({ ...state, chatgpt: { state: "connecting" } })!;
    rerender(<CloudProviders />);
    host.data = parseCloud({ ...state, chatgpt: { state: "connected", email: "a@b.c" } })!;
    rerender(<CloudProviders />);
    expect(screen.queryByText("You are using your ChatGPT plan")).toBeNull();
  });
});
