import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { ChatApi } from "@/api/client";
import { clearDraftChoice, useDraftChoice } from "./choice";
import { chipsOf } from "./drafts";
import { navigate } from "./route";
import { useStore } from "./store";
import { submit } from "./submit";

function host() {
  const createConversation = vi.fn((c: { id: string }) => Promise.resolve({ id: c.id }));
  const send = vi.fn((_id: string, _m: unknown) => Promise.resolve({ message_id: "m1" }));
  useStore.setState({
    api: { createConversation, send, base: "http://host/chat/v1", endpoint: { base: "http://host/chat/v1", token: "tok" } } as unknown as ChatApi,
    models: { models: [{ id: "light", name: "light", available: true, reasoning: [], vision: false, cloud: false }], default: "light" },
    settings: { web_search_default: true },
  } as never);
  return { createConversation, send };
}

describe("a new chat's first message", () => {
  beforeEach(() => {
    localStorage.clear();
    useDraftChoice.setState({ model: "light", reasoning: null, project: null });
  });
  afterEach(() => {
    clearDraftChoice();
    navigate(null);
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
