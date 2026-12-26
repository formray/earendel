import { act, cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { parseCloud } from "./cloud";
import { CloudProviders } from "./CloudProviders";
import anthropicMark from "./provider-icons/anthropic.svg";
import openaiMark from "./provider-icons/openai.svg";
import { pick } from "./pickInTest";
import { pref, usePrefs } from "./prefs";
import { openLink } from "./shell";

vi.mock("./shell", async (real) => ({ ...(await real<typeof import("./shell")>()), openLink: vi.fn() }));

const host = vi.hoisted(() => ({ data: undefined as ReturnType<typeof parseCloud> | undefined, sent: [] as [string, string, unknown][], answers: new Map<string, unknown>(), reload: vi.fn() }));
vi.mock("./host", async (real) => ({
  ...(await real<typeof import("./host")>()),
  useHostRead: () => ({ data: host.data, missing: false, loading: false, reload: host.reload }),
  hostSend: async (method: string, path: string, body?: unknown) => {
    host.sent.push([method, path, body]);
    const a = await host.answers.get(path);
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
  vi.clearAllMocks();
  host.sent = [];
  host.answers.clear();
  host.data = parseCloud(state)!;
});

const click = (name: string) => act(async () => fireEvent.click(screen.getByRole("button", { name })));
const toggle = (name: string) => act(async () => fireEvent.click(screen.getByRole("switch", { name })));

describe("Models › Cloud providers", () => {
  it("identifies each provider and exposes its access method, status and controls on one disclosure", async () => {
    render(<CloudProviders />);
    const plan = screen.getByRole("button", { name: "Open ChatGPT", description: /Plus\/Pro plan.*Not connected/ });
    expect(plan.querySelector("img")?.getAttribute("src")).toBe(openaiMark);
    const api = screen.getByRole("button", { name: "Open Anthropic", description: /API key.*No key/ });
    expect(api.querySelector("img")?.getAttribute("src")).toBe(anthropicMark);
    expect(api.getAttribute("aria-expanded")).toBe("false");
    await click("Open Anthropic");
    expect(api.getAttribute("aria-expanded")).toBe("true");
    expect(document.getElementById(api.getAttribute("aria-controls")!)?.contains(screen.getByLabelText("Anthropic API key"))).toBe(true);
    await click("Open Anthropic");
    expect(screen.queryByLabelText("Anthropic API key")).toBeNull();
    expect(host.sent).toEqual([]);
  });

  it("keeps plan sign-in, API spending and individual assignments in separate groups", () => {
    render(<CloudProviders />);
    const group = (name: string) => within(screen.getByRole("heading", { name }).closest("section")!);
    const plan = group("Subscription for Arc chats");
    const api = group("API access for Arc chats");
    const agents = group("External agents");
    expect(plan.getByRole("button", { name: "Continue with ChatGPT" })).toBeTruthy();
    expect(plan.queryByRole("progressbar")).toBeNull();
    for (const name of ["OpenAI", "Anthropic", "xAI", "Compatible endpoint"]) {
      expect(api.getByRole("button", { name: `Open ${name}` })).toBeTruthy();
    }
    expect(api.getAllByText("API key")).toHaveLength(3);
    expect(api.getByText("Optional key")).toBeTruthy();
    expect(api.getByRole("progressbar", { name: "Spent today" }).getAttribute("aria-valuenow")).toBe("25");
    expect(api.queryByText("ChatGPT")).toBeNull();
    expect(agents.getByText("Codex, Claude Code and Grok")).toBeTruthy();
    expect(agents.getByText(/\+ → Delegate.*Terminal → Sessions/)).toBeTruthy();
    expect(agents.queryByRole("button")).toBeNull();
    expect(agents.queryByText(/connected/i)).toBeNull();
    expect(host.sent).toEqual([]);
  });

  it("updates API usage on demand, on focus and at midnight without sending a write", async () => {
    vi.useFakeTimers();
    try {
      vi.setSystemTime(new Date(2026, 11, 25, 23, 59, 58));
      const { unmount } = render(<CloudProviders />);
      await click("Refresh spending");
      expect(host.reload).toHaveBeenCalledTimes(1);
      fireEvent.focus(window);
      expect(host.reload).toHaveBeenCalledTimes(2);
      act(() => vi.advanceTimersByTime(3_000));
      expect(host.reload).toHaveBeenCalledTimes(3);
      unmount();
      fireEvent.focus(window);
      expect(host.reload).toHaveBeenCalledTimes(3);
      expect(host.sent).toEqual([]);
    } finally { vi.useRealTimers(); }
  });

  it("shows a real subcent charge instead of zero or one whole cent", () => {
    host.data = parseCloud({ ...state, daily_budget_usd: 20, today: { calls: 3, spent_usd: 0.007122 } });
    render(<CloudProviders />);
    expect(screen.getByText("Today 0.007122 $ of 20.00 $ · 3 requests")).toBeTruthy();
  });

  it.each([
    [{ estimated_calls: 1, calculated_calls: 2 }, "Includes estimates"],
    [{ estimated_calls: 0, calculated_calls: 2, provider_calls: 1 }, "Provider charges and token costs"],
    [{ estimated_calls: 0, calculated_calls: 2 }, "Calculated from tokens"],
    [{ estimated_calls: 0, calculated_calls: 0 }, "Reported by the provider"],
    [{}, "Source unverified"],
    [{ estimated_calls: 0 }, "Source unverified"],
    [{ calculated_calls: 0 }, "Source unverified"],
    [{ estimated_calls: -1, calculated_calls: 0 }, "Source unverified"],
    [{ estimated_calls: 0, calculated_calls: 0.1 }, "Source unverified"],
  ] as const)("shows the source of today's API spending for %j separately from plan use", (counts, label) => {
    host.data = parseCloud({ ...state, today: { ...state.today, ...counts }, chatgpt: { state: "connected" } });
    render(<CloudProviders />);
    const api = within(screen.getByRole("heading", { name: "API access for Arc chats" }).closest("section")!);
    expect(api.getByText(label)).toBeTruthy();
    expect(api.getByText("Today 0.50 $ of 2.00 $ · 3 requests")).toBeTruthy();
    expect(screen.getAllByText(/^(Includes estimates|Calculated from tokens|Reported by the provider|Source unverified|Provider charges and token costs)$/)).toHaveLength(1);
    expect(host.sent).toEqual([]);
  });

  it("uses the updated source after saving and removes it when a new day has no API spend", async () => {
    const { rerender } = render(<CloudProviders />);
    host.answers.set("/cloud/config", { ...state, daily_budget_usd: 5, today: { ...state.today, estimated_calls: 0, calculated_calls: 3 } });
    await pick("Daily budget", "5.00 $ a day");
    expect(await screen.findByText("Calculated from tokens")).toBeTruthy();
    expect(screen.queryByText("Source unverified")).toBeNull();
    host.data = parseCloud({ ...state, daily_budget_usd: 5, today: { spent_usd: 0, calls: 0, estimated_calls: 0, calculated_calls: 0 }, chatgpt: { state: "connected" } });
    rerender(<CloudProviders />);
    expect(screen.getByText("Today 0.00 $ of 5.00 $ · 0 requests")).toBeTruthy();
    expect(screen.queryByText(/^(Includes estimates|Calculated from tokens|Reported by the provider|Source unverified|Provider charges and token costs)$/)).toBeNull();
  });

  it.each([
    [0.0001234567, "0.0001234567"],
    [0.012345, "0.012345"],
    [0.1 + 0.2, "0.30"],
    [2.019000003, "2.019000003"],
    [0.000000012, "0.000000012"],
    [0.00000000001, "< 0.000000001"],
  ] as const)("keeps fractional cents visible for %s", (amount, shown) => {
    host.data = parseCloud({ ...state, today: { calls: 1, spent_usd: amount } });
    render(<CloudProviders />);
    expect(screen.getByText(`Today ${shown} $ of 2.00 $ · 1 request`)).toBeTruthy();
  });

  it("shows individual receipts on demand without sending content, changing keys or treating plan calls as API spend", async () => {
    const record = { t: 1798239010, provider: "xai", model: "grok-4.3", outcome: "ok", cost_usd: 0.0018531, cost_source: "provider", input_tokens: 1118, output_tokens: 236 };
    host.answers.set("/cloud/history", { records: [
      { ...record, request_id: "PRIVATE", prompt: "PRIVATE" },
      { ...record, provider: "anthropic", model: "claude-haiku-5-5", cost_usd: 0.0001643, cost_source: "calculated" },
      { ...record, t: 1798152610, cost_usd: 0.007122, cost_source: "estimated", usage_estimated: true },
      { ...record, provider: "chatgpt", model: "gpt-6-luna", cost_usd: 0, cost_source: "plan" },
      { ...record, outcome: "failed_before_answer", cost_usd: 0, cost_source: "none" },
      { ...record, t: -1, model: "PRIVATE" },
    ] });
    host.data = parseCloud({ ...state, models: [{ name: "cloud/xai/grok-4.3", label: "Grok 4.3" }] });
    render(<CloudProviders />);
    expect(host.sent).toEqual([]);
    await click("Request history");
    const list = within(await screen.findByRole("list", { name: "Request history" }));
    expect(list.getAllByRole("listitem")).toHaveLength(5);
    expect(list.getAllByText("Grok 4.3").length).toBeGreaterThan(0);
    for (const label of ["0.0018531 $", "0.0001643 $", "0.007122 $", "ChatGPT plan", "No response", "From provider", "From tokens", "Estimate"]) {
      expect(list.getByText(label)).toBeTruthy();
    }
    expect(screen.queryByText(/PRIVATE/)).toBeNull();
    expect(host.sent).toEqual([["GET", "/cloud/history", undefined]]);
    await click("Request history");
    expect(screen.queryByRole("list", { name: "Request history" })).toBeNull();
    expect(screen.getByText("Today 0.50 $ of 2.00 $ · 3 requests")).toBeTruthy();
  });

  it("distinguishes no receipts from a failed history read", async () => {
    host.answers.set("/cloud/history", new Error("PRIVATE"));
    render(<CloudProviders />);
    await click("Request history");
    expect(await screen.findByText("Request history is unavailable.")).toBeTruthy();
    expect(screen.queryByText(/PRIVATE/)).toBeNull();
    await click("Request history");
    host.answers.set("/cloud/history", { records: [] });
    await click("Request history");
    expect(await screen.findByText("No requests recorded yet.")).toBeTruthy();
  });

  it("keeps plan controls available when the API budget is exhausted", async () => {
    host.data = parseCloud({ ...state, daily_budget_usd: 0.5, chatgpt: { state: "connected" } });
    render(<CloudProviders />);
    expect(screen.getByRole("progressbar", { name: "Spent today" }).getAttribute("aria-valuenow")).toBe("100");
    await click("Open ChatGPT");
    expect(screen.getByRole("button", { name: "Manage usage" })).toBeTruthy();
    expect(screen.getByText(/counts toward the plan’s limit/)).toBeTruthy();
    await click("Disconnect");
    expect(screen.getByRole("alertdialog", { name: "Disconnect ChatGPT?" })).toBeTruthy();
    expect(host.sent).toEqual([]);
  });

  it("distinguishes an account lacking plan permission from an active plan", () => {
    host.data = parseCloud({ ...state, chatgpt: { state: "plan_disabled" } });
    render(<CloudProviders />);
    expect(screen.getByText("Plan access required")).toBeTruthy();
    expect(screen.getByRole("button", { name: "Reconnect" })).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "Open ChatGPT" }));
    expect(screen.getByText(/without permission to use the plan/)).toBeTruthy();
    expect(screen.getAllByRole("button", { name: "Reconnect" })).toHaveLength(1);
    expect(screen.getByRole("button", { name: "Disconnect" })).toBeTruthy();
    expect(host.sent).toEqual([]);
  });

  it("turns the cloud off and says so once, in the row's own description (CloudSettingsView.swift `say`)", async () => {
    render(<CloudProviders />);
    host.answers.set("/cloud/config", { ...state, enabled: false });
    await act(async () => fireEvent.click(screen.getByRole("switch", { name: "Use cloud models" })));
    expect(host.sent).toEqual([["POST", "/cloud/config", { enabled: false }]]);
    expect(screen.getAllByText("Arc chats use local models while cloud models are off.")).toHaveLength(1);
    expect(screen.getByRole("switch", { name: "OpenAI on" }).hasAttribute("disabled")).toBe(true);
    expect(screen.getByText("Codex, Claude Code and Grok")).toBeTruthy();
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

  it("can cancel a removal and replace a saved key without keeping the former offers", async () => {
    host.answers.set("/cloud/connect", { models: [{ id: "another", label: "Another model", input_per_mtok: 1, output_per_mtok: 2 }] });
    render(<CloudProviders />);
    await click("Open OpenAI");
    await click("Refresh");
    expect(screen.getByRole("switch", { name: "Another model" })).toBeTruthy();
    await click("Edit");
    await click("Remove");
    await click("Cancel");
    fireEvent.change(screen.getByLabelText("OpenAI API key"), { target: { value: "test-replacement" } });
    await click("Save key");
    expect(host.sent).toEqual([
      ["POST", "/cloud/connect", { provider: "openai" }],
      ["POST", "/cloud/key", { provider: "openai", key: "test-replacement" }],
    ]);
    expect(screen.queryByLabelText("OpenAI API key")).toBeNull();
    expect(screen.queryByRole("switch", { name: "Another model" })).toBeNull();
    expect(screen.getByText("Refresh the list of available models.")).toBeTruthy();
  });

  it("waits for the host before allowing another model or budget change", async () => {
    let finish!: (value: typeof state) => void;
    host.answers.set("/cloud/config", new Promise<typeof state>((resolve) => { finish = resolve; }));
    render(<CloudProviders />);
    await click("Open OpenAI");
    await toggle("GPT-5.2");
    const control = () => screen.getByRole<HTMLButtonElement>("switch", { name: "GPT-5.2" });
    const budget = () => screen.getByRole<HTMLButtonElement>("combobox", { name: "Daily budget" });
    expect(control().disabled).toBe(true);
    expect(budget().disabled).toBe(true);
    fireEvent.click(control());
    expect(host.sent).toHaveLength(1);
    await act(async () => finish(state));
    expect(control().disabled).toBe(false);
    expect(budget().disabled).toBe(false);
  });

  it("discards a cancelled key change and keeps a refused edit open with no secret", async () => {
    render(<CloudProviders />);
    await click("Open OpenAI");
    await click("Edit");
    const key = () => screen.getByLabelText<HTMLInputElement>("OpenAI API key");
    fireEvent.change(key(), { target: { value: "temporary" } });
    await click("Cancel");
    await click("Edit");
    expect(key().value).toBe("");
    await click("Save key");
    expect(screen.getByText("First paste the key.")).toBeTruthy();
    expect(host.sent).toEqual([]);
    host.answers.set("/cloud/key", new Error("locked"));
    fireEvent.change(key(), { target: { value: "dummy" } });
    await act(async () => fireEvent.keyDown(key(), { key: "Enter" }));
    expect(screen.getByText("Not saved: locked")).toBeTruthy();
    expect(key().value).toBe("");
    expect(host.sent).toEqual([["POST", "/cloud/key", { provider: "openai", key: "dummy" }]]);
  });

  it("does not leave an unsaved model selected, including in the next change", async () => {
    host.answers.set("/cloud/connect", { models: [
      { ...state.providers.openai.models[0], chosen: true },
      { id: "gpt-5-mini", label: "GPT-5 mini", input_per_mtok: 0.25, output_per_mtok: 2 },
    ] });
    host.answers.set("/cloud/config", new Error("offline"));
    render(<CloudProviders />);
    await click("Open OpenAI");
    await click("Refresh");
    await toggle("GPT-5 mini");
    expect(screen.getByText("Not saved: offline")).toBeTruthy();
    expect(screen.getByRole("switch", { name: "GPT-5 mini" }).getAttribute("aria-checked")).toBe("false");
    host.answers.set("/cloud/config", { ...state, providers: { ...state.providers, openai: { ...state.providers.openai, models: [] } } });
    await toggle("GPT-5.2");
    expect(host.sent.at(-1)).toEqual(["POST", "/cloud/config", { openai: { enabled: true, models: [] } }]);
  });

  it("does not advertise a suggested model when the first automatic save failed", async () => {
    host.answers.set("/cloud/connect", { models: [{ id: "gpt-5-mini", label: "GPT-5 mini", input_per_mtok: 0.25, output_per_mtok: 2, default: true }] });
    host.answers.set("/cloud/config", new Error("offline"));
    render(<CloudProviders />);
    await click("Open OpenAI");
    await click("Refresh");
    expect(screen.getByRole("switch", { name: "GPT-5 mini" }).getAttribute("aria-checked")).toBe("false");
  });

  it("can forget a keyless endpoint and its models after confirmation", async () => {
    host.data = parseCloud({ ...state, providers: { ...state.providers, custom: {
      ...state.providers.custom, enabled: true, base_url: "http://127.0.0.1:1234"
    } } })!;
    render(<CloudProviders />);
    await click("Open Compatible endpoint");
    await click("Forget address");
    expect(host.sent).toEqual([]);
    await click("Disconnect endpoint");
    expect(host.sent).toEqual([["POST", "/cloud/config", { custom: { forget_address: true } }]]);
    expect((screen.getByRole("textbox", { name: "Address" }) as HTMLInputElement).value).toBe("");
  });

  it("checks a custom address before posting and offers a refresh without requiring a key", async () => {
    render(<CloudProviders />);
    await click("Set up");
    const field = screen.getByRole("textbox", { name: "Address" });
    fireEvent.change(field, { target: { value: "http://localhost.example" } });
    await click("Save address");
    expect(host.sent).toEqual([]);
    const base_url = "http://127.0.0.1:1234";
    host.answers.set("/cloud/config", { ...state, providers: { ...state.providers, custom: { ...state.providers.custom, enabled: true, base_url } } });
    fireEvent.change(field, { target: { value: " " + base_url + " " } });
    await act(async () => fireEvent.keyDown(field, { key: "Enter" }));
    expect(host.sent).toEqual([["POST", "/cloud/config", { custom: { base_url, enabled: true } }]]);
    expect(screen.getByLabelText("Compatible endpoint API key")).toBeTruthy();
    host.answers.set("/cloud/connect", new Error("unreachable"));
    await click("Refresh");
    expect(screen.getByText("Not connected: unreachable")).toBeTruthy();
    host.answers.set("/cloud/connect", { models: [] });
    await click("Refresh");
    expect(screen.getByText("No chat models available at this endpoint.")).toBeTruthy();
    for (const n of [1, 2]) {
      host.answers.set("/cloud/connect", { models: Array.from({ length: n }, (_, i) => ({ id: "local-" + i, label: "Local " + i, input_per_mtok: 0, output_per_mtok: 0 })) });
      await click("Refresh");
      expect(screen.getByText(n === 1 ? "1 model available." : "2 models available.")).toBeTruthy();
      expect(screen.queryByText(/for your key/i)).toBeNull();
    }
  });

  it("keeps the provider switch and selected models independent, and handles quick budgets", async () => {
    render(<CloudProviders />);
    await toggle("OpenAI on");
    await click("Open OpenAI");
    await toggle("GPT-5.2");
    await pick("Daily budget", "5.00 $ a day");
    expect(host.sent).toEqual([
      ["POST", "/cloud/config", { openai: { enabled: false } }],
      ["POST", "/cloud/config", { openai: { models: [] } }],
      ["POST", "/cloud/config", { daily_budget_usd: 5 }],
    ]);
  });

  it("opens the provider key page and ChatGPT usage separately, cancels and confirms a disconnect", async () => {
    host.data = parseCloud({ ...state, chatgpt: { state: "connected" } });
    host.answers.set("/cloud/chatgpt/disconnect", { ...state, revoked: false });
    render(<CloudProviders />);
    await click("Open xAI");
    await click("Create a key…");
    expect(openLink).toHaveBeenLastCalledWith("https://console.x.ai/team/default/api-keys");
    await click("Open ChatGPT");
    await click("Manage usage");
    expect(openLink).toHaveBeenLastCalledWith("https://chatgpt.com/settings/usage");
    await click("Disconnect");
    await click("Cancel");
    expect(host.sent).toEqual([]);
    await click("Disconnect");
    await click("Disconnect");
    expect(host.sent).toEqual([["POST", "/cloud/chatgpt/disconnect", undefined]]);
    expect(screen.getAllByText(/did not confirm the revocation/).length).toBeGreaterThan(0);
  });

  it("polls only while waiting for the browser sign-in", () => {
    vi.useFakeTimers();
    try {
      host.data = parseCloud({ ...state, chatgpt: { state: "connecting" } });
      const { rerender } = render(<CloudProviders />);
      act(() => vi.advanceTimersByTime(4_000));
      expect(host.reload).toHaveBeenCalledTimes(2);
      host.data = parseCloud(state);
      rerender(<CloudProviders />);
      act(() => vi.advanceTimersByTime(4_000));
      expect(host.reload).toHaveBeenCalledTimes(2);
    } finally { vi.useRealTimers(); }
  });

  it("signs in to ChatGPT through the engine", async () => {
    render(<CloudProviders />);
    await act(async () => fireEvent.click(screen.getAllByRole("button", { name: "Continue with ChatGPT" })[0]!));
    expect(host.sent).toEqual([["POST", "/cloud/chatgpt/connect", undefined]]);
  });

  it("lets a person reconnect and retry a failed plan sign-in, leaving the API settings alone", async () => {
    host.data = parseCloud({ ...state, chatgpt: { state: "needs_sign_in" } });
    host.answers.set("/cloud/chatgpt/connect", new Error("offline"));
    render(<CloudProviders />);
    await click("Open ChatGPT");
    await click("Reconnect");
    expect(screen.getAllByText("Failed: offline").length).toBeGreaterThan(0);
    host.answers.set("/cloud/chatgpt/connect", { ...state, chatgpt: { state: "connecting" } });
    await click("Reconnect");
    expect(screen.queryByText("Failed: offline")).toBeNull();
    host.answers.set("/cloud/chatgpt/connect", state);
    await click("Try again");
    expect(host.sent).toEqual(Array(3).fill(["POST", "/cloud/chatgpt/connect", undefined]));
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
