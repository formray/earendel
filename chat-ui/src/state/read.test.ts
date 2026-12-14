import { describe, expect, it } from "vitest";
import type { Conversation } from "@/contract";
import { isUnread, shouldMarkRead } from "./read";

const conv = (updated_at: number, last_read_at?: number | null) => ({ id: "c", title: "t", created_at: 0, updated_at, pinned: false, archived: false, last_read_at }) as Conversation;

describe("read state", () => {
  it("a chat seen once becomes unread when something new arrives later", () => {
    expect(isUnread(conv(10_000, 1_000))).toBe(true);
    expect(isUnread(conv(1_500, 1_000))).toBe(true); // half a second after it was read (1.29.2: reading leaves updated_at)
    expect(isUnread(conv(1_000, 1_000))).toBe(false);
  });

  it("a chat never marked read is marked on screen, so a later answer elsewhere shows the dot", () => {
    expect(shouldMarkRead(conv(5_000, null))).toBe(true);
    expect(shouldMarkRead(conv(5_000, undefined))).toBe(true);
    expect(shouldMarkRead(conv(10_000, 1_000))).toBe(true);
    expect(shouldMarkRead(conv(1_000, 1_000))).toBe(false);
  });

  it("never shows a dot on a chat that was never opened (imported ones)", () => {
    expect(isUnread(conv(5_000, null))).toBe(false);
  });
});
