import { act, renderHook } from "@testing-library/react";
import { afterEach, describe, expect, it } from "vitest";
import type { Conversation } from "@/contract";
import { emptyApp } from "./app";
import { choose, clearDraftChoice, useDraftChoice, useShownChoice } from "./choice";
import { navigate } from "./route";
import { useStore } from "./store";

/** The address changes as a click does: the hashchange arrives after it. */
const routed = () => act(() => new Promise<void>((r) => setTimeout(r, 0)));

const chat: Conversation = { id: "c1", title: "Greeter", created_at: 1, updated_at: 1, pinned: false, archived: false, personal_memory: true, params: {}, variables: {}, seq: 1, model: "cloud/gpt" };

describe("the shown chat's choice (one writer for the composer and the cloud chip)", () => {
  afterEach(async () => {
    navigate(null);
    await routed();
    clearDraftChoice();
    sessionStorage.clear();
  });

  it("a new chat's choice is the draft, which choose() changes and the chip can read", () => {
    navigate(null);
    const { result } = renderHook(() => useShownChoice());
    expect(result.current.model).toBeNull();
    act(() => choose(null, { model: "cloud/gpt" }));
    expect(result.current.model).toBe("cloud/gpt");
    expect(useDraftChoice.getState().model).toBe("cloud/gpt");
  });

  it("a saved chat's choice is its own, not the draft", () => {
    useStore.setState({ conv: null, app: { ...emptyApp(), conversations: { c1: chat } } });
    act(() => choose(null, { model: "light" }));
    act(() => navigate("c1"));
    const { result } = renderHook(() => useShownChoice());
    expect(result.current.model).toBe("cloud/gpt");
  });

  // rc.17 walk (2026-12-09): he picked Inkling 2 Mini, opened a new chat and found Auto again. 0.5's chat
  // (Open WebUI 0.11.4, Chat.svelte initNewChat) started a new chat with the model of the chat last shown,
  // kept for the window's session (sessionStorage.selectedModels); 0.6 cleared it.
  it("a new chat starts with the model of the chat last shown, as 0.5", async () => {
    const inkling: Conversation = { ...chat, id: "c2", model: "medium" };
    const auto: Conversation = { ...chat, id: "c3", model: null };
    useStore.setState({ conv: null, app: { ...emptyApp(), conversations: { c1: chat, c2: inkling, c3: auto } } });
    // Picked on the new chat, then the chat is made with it (submit clears the draft and shows the chat).
    navigate(null);
    await routed();
    act(() => choose(null, { model: "medium", reasoning: "high" }));
    clearDraftChoice();
    navigate("c2");
    await routed();
    navigate(null);
    await routed();
    expect(useDraftChoice.getState().model).toBe("medium");
    expect(useDraftChoice.getState().reasoning).toBeNull();
    // Another chat opened to look at it: its model is the one the next new chat starts with.
    navigate("c1");
    await routed();
    navigate(null);
    await routed();
    expect(useDraftChoice.getState().model).toBe("cloud/gpt");
    // A chat on Auto: the new chat is on Auto too.
    navigate("c3");
    await routed();
    navigate(null);
    await routed();
    expect(useDraftChoice.getState().model).toBeNull();
  });
});
