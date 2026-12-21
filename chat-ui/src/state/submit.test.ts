import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { ChatApi } from "@/api/client";
import { clearDraftChoice, useDraftChoice } from "./choice";
import { saveVariables, useDraftVariables } from "./chatVariables";
import { setMemory, useDraftMemory } from "./personalMemory";
import { chipsOf } from "./drafts";
import { newChatIn } from "./projects";
import { currentRoute, navigate } from "./route";
import { useStore } from "./store";
import { submit } from "./submit";

function host() {
  const createConversation = vi.fn((c: { id: string }) => Promise.resolve({ id: c.id }));
  const send = vi.fn((_id: string, _m: unknown) => Promise.resolve({ message_id: "m1" }));
  const patchConversation = vi.fn(() => Promise.resolve({}));
  useStore.setState({
    api: { createConversation, patchConversation, send, base: "http://host/chat/v1", endpoint: { base: "http://host/chat/v1", token: "tok" } } as unknown as ChatApi,
    models: { models: [{ id: "light", name: "light", available: true, reasoning: [], vision: false, cloud: false }], default: "light" },
    settings: { web_search_default: true },
  } as never);
  return { createConversation, patchConversation, send };
}

describe("a new chat's first message", () => {
  beforeEach(() => {
    localStorage.clear();
    useDraftChoice.setState({ model: "light", reasoning: null, project: null });
  });
  afterEach(() => {
    clearDraftChoice();
    useDraftVariables.setState({ values: {} });
    useDraftMemory.setState({ on: true });
    navigate(null);
  });

  it("respects New chat even when the window opened on a conversation link", () => {
    const original = location.href;
    try {
      history.replaceState(null, "", "/earendel/chat/c/old");
      expect(currentRoute()).toBe("old");
      newChatIn("project-b");
      expect(currentRoute()).toBeNull();
    } finally {
      history.replaceState(null, "", original);
    }
  });

  it.each(["saved", "draft", "another tab"])("a late first send cannot reclaim a newer selection (%s)", async (target) => {
    const h = host();
    newChatIn("project-a");
    let accept!: () => void;
    const pending = new Promise<{ message_id: string }>((resolve) => {
      accept = () => resolve({ message_id: "m1" });
    });
    h.send.mockReturnValueOnce(pending);
    const first = submit(null, { text: "First" });
    await vi.waitFor(() => expect(h.send).toHaveBeenCalledOnce());
    if (target === "saved") navigate("existing");
    else if (target === "draft") newChatIn("project-b");
    else navigate(null);
    accept();
    const a = await first;
    expect(currentRoute()).toBe(target === "saved" ? "existing" : null);
    if (target === "draft") {
      expect(useDraftChoice.getState().project).toBe("project-b");
      const b = await submit(null, { text: "Second" });
      expect(b.conversationId).not.toBe(a.conversationId);
      expect(h.createConversation).toHaveBeenLastCalledWith(expect.objectContaining({ id: b.conversationId, project: "project-b" }));
      expect(h.send).toHaveBeenLastCalledWith(b.conversationId, expect.objectContaining({ text: "Second" }));
      expect(currentRoute()).toBe(b.conversationId);
    }
  });

  it("uses the memory switch and variables from Send even when creation finishes in another draft", async () => {
    const h = host();
    newChatIn("project-a");
    setMemory(null, false);
    await saveVariables(null, { word: "first", onlyFirst: true });
    const first = submit(null, { text: "First" }); // createConversation has not resolved yet
    newChatIn("project-b");
    setMemory(null, true);
    await saveVariables(null, { word: "second" });
    const a = await first;
    expect(h.patchConversation.mock.calls).toEqual([
      [a.conversationId, { personal_memory: false }],
      [a.conversationId, { variables: { word: "first", onlyFirst: true } }],
    ]);
    expect(useDraftVariables.getState().values).toEqual({ word: "second" });
    expect(useDraftMemory.getState().on).toBe(true);
    const b = await submit(null, { text: "Second" });
    expect(h.patchConversation).toHaveBeenLastCalledWith(b.conversationId, { variables: { word: "second" } });
  });

  it("does not turn a newer draft's private memory switch back on", async () => {
    const h = host();
    newChatIn("project-a");
    const first = submit(null, { text: "First" });
    newChatIn("project-b");
    setMemory(null, false);
    await first;
    expect(h.patchConversation).not.toHaveBeenCalled();
    expect(useDraftMemory.getState().on).toBe(false);
  });

  it("keeps memory off and the original variables for retry when the host refuses the first send", async () => {
    const h = host();
    h.send.mockRejectedValueOnce(new Error("refused"));
    setMemory(null, false);
    await saveVariables(null, { word: "first" });
    await expect(submit(null, { text: "First" })).rejects.toThrow("refused");
    expect(useDraftMemory.getState().on).toBe(false);
    expect(useDraftVariables.getState().values).toEqual({ word: "first" });
  });

  // rc.20 gate (live, 2026-12-11): web search turned off in a new chat, the first message went without it, and the
  // chat it made opened with web search on again, so the next message searched the web.
  it("keeps the web search the person turned off with the chat it makes", async () => {
    const h = host();
    const r = await submit(null, { text: "Which Go is the latest?", webSearch: false });
    expect(h.send).toHaveBeenCalledWith(r.conversationId, expect.objectContaining({ tools: { web_search: false } }));
    expect(chipsOf(r.conversationId).web).toBe(false);
  });

  it("leaves nothing to keep when the toggle is the person's default", async () => {
    host();
    const r = await submit(null, { text: "Hello", webSearch: true });
    expect(chipsOf(r.conversationId).web).toBeUndefined();
  });
});
