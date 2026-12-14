import { act, cleanup, renderHook } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { ChatApi } from "@/api/client";
import type { Conversation } from "@/contract";
import { emptyApp } from "@/state/app";
import { useStore } from "@/state/store";
import { forgetMarks, useMarkRead } from "./markRead";

// Read long ago and nothing new since: today's rule alone would never mark it again, and the host's archive
// (B.6) would take it from under the person's eyes once its days had passed.
const old: Conversation = { id: "c1", title: "Old", created_at: 1, updated_at: 1_000, pinned: false, archived: false, personal_memory: true, params: {}, variables: {}, last_read_at: 1_000, seq: 1 };

function setup() {
  const patchConversation = vi.fn(() => Promise.resolve(old));
  useStore.setState({ api: { patchConversation } as unknown as ChatApi, app: { ...emptyApp(), conversations: { c1: old } } });
  return patchConversation;
}

describe("the chat on screen is marked read (B.6's 10-minute window)", () => {
  beforeEach(() => {
    vi.useFakeTimers();
    forgetMarks();
  });
  afterEach(() => {
    cleanup();
    vi.useRealTimers();
  });

  it("when it opens, even with nothing new", () => {
    const patch = setup();
    renderHook(() => useMarkRead(old));
    expect(patch).toHaveBeenCalledTimes(1);
    expect(patch).toHaveBeenCalledWith("c1", { last_read_at: Date.now() });
  });

  it("when the window gets focus again, once for a focus and a visibility change together", () => {
    const patch = setup();
    renderHook(() => useMarkRead(old));
    act(() => vi.advanceTimersByTime(11 * 60_000));
    window.dispatchEvent(new Event("focus"));
    document.dispatchEvent(new Event("visibilitychange"));
    expect(patch).toHaveBeenCalledTimes(2);
    expect(patch).toHaveBeenLastCalledWith("c1", { last_read_at: Date.now() });
  });

  it("not while the page is hidden; a later focus marks it", () => {
    const patch = setup();
    const hidden = vi.spyOn(document, "hidden", "get").mockReturnValue(true);
    renderHook(() => useMarkRead(old));
    expect(patch).not.toHaveBeenCalled();
    hidden.mockReturnValue(false);
    window.dispatchEvent(new Event("focus"));
    expect(patch).toHaveBeenCalledTimes(1);
    hidden.mockRestore();
  });

  it("no longer after the chat leaves the screen", () => {
    const patch = setup();
    const { unmount } = renderHook(() => useMarkRead(old));
    unmount();
    act(() => vi.advanceTimersByTime(60_000));
    window.dispatchEvent(new Event("focus"));
    expect(patch).toHaveBeenCalledTimes(1);
  });

  it("and again when something new arrives while it is on screen", () => {
    const patch = setup();
    const { rerender } = renderHook(({ c }) => useMarkRead(c), { initialProps: { c: old } });
    rerender({ c: { ...old, updated_at: Date.now() + 10_000 } });
    act(() => vi.advanceTimersByTime(1300));
    expect(patch).toHaveBeenCalledTimes(2);
  });
});
