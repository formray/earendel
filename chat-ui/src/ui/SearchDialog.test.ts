import { describe, expect, it } from "vitest";
import type { SearchHit } from "@/contract";
import { oneRowPerChat } from "./SearchDialog";

const hit = (conversation_id: string, message_id: string | null, snippet = "", title = "Solar system"): SearchHit => ({ conversation_id, message_id, title, snippet, at: 1 });

describe("chat search rows (B3)", () => {
  it("lists a chat once when its title and one of its messages both match", () => {
    // Walk 2026-12-08 row 1.10: «solar» listed the same chat twice, the title hit and the message hit.
    const rows = oneRowPerChat([hit("a", null, ""), hit("a", "m1", "a solar system in three.js")]);
    expect(rows).toEqual([hit("a", "m1", "a solar system in three.js")]);
  });

  it("keeps two chats that only share a title apart, in the host's order", () => {
    const rows = oneRowPerChat([hit("a", null), hit("b", null), hit("a", "m1", "x")]);
    expect(rows.map((r) => r.conversation_id)).toEqual(["a", "b"]);
  });

  it("keeps the first matching message of a chat when several match", () => {
    const rows = oneRowPerChat([hit("a", "m1", "first"), hit("a", "m2", "second")]);
    expect(rows).toEqual([hit("a", "m1", "first")]);
  });
});
