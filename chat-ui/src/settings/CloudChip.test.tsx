import { useProposalOpener } from "@/state/idleComposer";
import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { ChatApi } from "@/api/client";
import type { Conversation, ModelChoice } from "@/contract";
import { choose, clearDraftChoice, useDraftChoice } from "@/state/choice";
import { fromSnapshot } from "@/state/conversation";
import { useHostStatus } from "@/state/hostStatus";
import { useStore } from "@/state/store";
import { CloudChip } from "./CloudChip";

// The chip on the status bar, from the host's status (`status.cloud`) and the shown chat's model.

const gate = (patch: Record<string, unknown> = {}) => ({
  enabled: true,
  daily_budget_usd: 2,
  active: 0,
  today: { spent_usd: 0.1234, calls: 3 },
  models: [
    { name: "cloud/anthropic/claude-sonnet-5-5", label: "Claude Sonnet 5.5", provider: "Anthropic" },
    { name: "cloud/chatgpt/gpt-test", label: "GPT Test", provider: "ChatGPT", plan: true },
  ],
  providers: { anthropic: { label: "Anthropic", enabled: true, has_key: true, models: [] } },
  chatgpt: { state: "connected", plan_usage: true, usage_url: "https://chatgpt.com/settings/usage?from=earendel" },
  ...patch,
});
const chat = (model: string | null): Conversation => ({ id: "c1", title: "T", created_at: 1, updated_at: 1, pinned: false, archived: false, personal_memory: true, params: {}, variables: {}, current_message_id: null, seq: 1, model });
const showing = (model: string | null) => useStore.setState({ conv: fromSnapshot({ conversation: chat(model), messages: [], jobs: [], approvals: [], seq: 1 }) });
// The cloud models the chat's v1 `GET /models` offers: only those can be chosen (S2 1.15.4 refuses any other).
const v1 = (...ids: string[]): ModelChoice[] => ids.map((id) => ({ id, name: id, available: true, reasoning: [], vision: false, cloud: true }));
const offering = (...ids: string[]) => useStore.setState({ models: { models: v1(...ids), default: null } });
const chip = () => screen.queryByRole("button", { name: /^(Cloud|ChatGPT|On the Mac|Data leaving)/ });
const openMenu = async () => {
  chip()!.focus();
  await act(async () => fireEvent.keyDown(chip()!, { key: "Enter" }));
};
const option = (name: RegExp) => screen.getByRole("menuitemradio", { name });

beforeEach(() => {
  location.hash = "#/c/c1";
  useHostStatus.setState({ status: { cloud: gate() } });
  showing(null);
  offering("cloud/anthropic/claude-sonnet-5-5", "cloud/chatgpt/gpt-test");
});
afterEach(() => {
  cleanup();
  clearDraftChoice();
  delete (window as { earendelShell?: unknown }).earendelShell;
});

describe("the status bar's cloud chip", () => {
  it("distinguishes local chat from the current external agent, scoped to this project", () => {
    const row = { id:"x",conversation_id:"c1",agent:"claude",task:"Review",mode:"review",status:"running",result:"",started_at:1,finished_at:null,exit_code:null } as const;
    const feed = { conversation:"c1",project:"p",rows:[row],plans:{},checks:{},waiting:[] };
    try {
      useProposalOpener.setState({target:{id:"c1",project:"p",show:vi.fn()},feed});
      render(<CloudChip />);
      expect(chip()!.textContent).toBe("Cloud delegation · Claude Code");
      act(() => useProposalOpener.setState({ feed: { ...feed, rows: [{ ...row, agent: "codex", model: "gpt-6.3-astra" }] } }));
      expect(chip()!.textContent).toBe("Cloud delegation · Codex · GPT-6.3 Astra");
      act(() => useProposalOpener.setState({feed:{...feed,project:"other"}}));
      expect(chip()!.textContent).toBe("On the Mac");
      act(() => useProposalOpener.setState({feed:{...feed,rows:[{...row,agent:"codex-local"}]}}));
      expect(chip()!.textContent).toBe("On the Mac");
    } finally {
      useProposalOpener.setState({target:null,feed:null});
    }
  });

  it("identifies local inference and discloses cloud delegation in the spoken label", () => {
    render(<CloudChip />);
    expect(chip()!.textContent).toBe("On the Mac");
    expect(chip()!.getAttribute("aria-label")).toBe("On the Mac. Arc uses a local model. If you approve a cloud delegation, the task and project files may leave your Mac.");
  });

  it("names the chat's cloud model with today's budget, and follows the host's status", () => {
    showing("cloud/anthropic/claude-sonnet-5-5");
    render(<CloudChip />);
    expect(chip()!.textContent).toBe("Cloud: Claude Sonnet 5.5 · Today 0.12 $ of 2.00 $");
    act(() => useHostStatus.setState({ status: { cloud: gate({ active: 1 }) } }));
    expect(chip()!.textContent).toBe("Data leaving the Mac");
    act(() => useHostStatus.setState({ status: { cloud: gate({ enabled: false }) } }));
    expect(chip()).toBeNull();
  });

  it("on the ChatGPT plan, opens where the plan's usage is managed", async () => {
    const openExternal = vi.fn(async () => {});
    (window as { earendelShell?: unknown }).earendelShell = { openExternal };
    showing("cloud/chatgpt/gpt-test");
    render(<CloudChip />);
    expect(chip()!.textContent).toBe("ChatGPT: GPT Test · Uses your plan");
    await openMenu();
    expect(screen.getByRole("menu").textContent).toContain("ChatGPT › Settings › Usage");
    await act(async () => fireEvent.click(screen.getByRole("menuitem", { name: "Manage ChatGPT usage…" })));
    expect(openExternal).toHaveBeenCalledWith("https://chatgpt.com/settings/usage?from=earendel");
  });

  it("on a new chat names the model chosen for it, and its menu changes that choice", async () => {
    location.hash = "#/";
    useStore.setState({ conv: null });
    act(() => choose(null, { model: "cloud/anthropic/claude-sonnet-5-5" }));
    render(<CloudChip />);
    expect(chip()!.textContent).toBe("Cloud: Claude Sonnet 5.5 · Today 0.12 $ of 2.00 $");
    await openMenu();
    expect(option(/^Claude Sonnet 5.5 · Anthropic/).getAttribute("aria-checked")).toBe("true");
    await act(async () => fireEvent.click(option(/^On the Mac \(Arc/)));
    expect(useDraftChoice.getState().model).toBeNull();
    expect(chip()!.textContent).toBe("On the Mac");
  });

  it("on a saved chat, the menu marks the chat's model and saves another one on the host", async () => {
    const patchConversation = vi.fn(() => Promise.resolve(chat("cloud/chatgpt/gpt-test")));
    useStore.setState({ api: { patchConversation } as Partial<ChatApi> as ChatApi });
    showing("cloud/anthropic/claude-sonnet-5-5");
    render(<CloudChip />);
    await openMenu();
    expect(screen.getAllByRole("menuitemradio").map((o) => o.getAttribute("aria-checked"))).toEqual(["false", "true", "false"]);
    await act(async () => fireEvent.click(option(/^GPT Test \(with your plan/)));
    expect(patchConversation).toHaveBeenCalledWith("c1", { model: "cloud/chatgpt/gpt-test", reasoning: null });
    expect(chip()!.textContent).toBe("ChatGPT: GPT Test · Uses your plan");
  });

  it("while data leaves the Mac with the gate off, it says so and offers no choice", async () => {
    useHostStatus.setState({ status: { cloud: gate({ enabled: false, active: 1 }) } });
    render(<CloudChip />);
    expect(chip()!.textContent).toBe("Data leaving the Mac");
    await openMenu();
    expect(screen.queryAllByRole("menuitemradio")).toEqual([]);
  });

  it("offers only the cloud models the chat can use, and says so while it can use none", async () => {
    offering();
    showing("cloud/anthropic/claude-sonnet-5-5");
    render(<CloudChip />);
    await openMenu();
    expect(screen.getAllByRole("menuitemradio").map((o) => o.textContent)).toEqual(["On the Mac (Arc’s local model)"]);
    expect(screen.getByRole("menu").textContent).toContain("Cloud models cannot be chosen in this chat yet.");
  });
});
