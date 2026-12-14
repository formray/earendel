import { describe, expect, it } from "vitest";
import type { Message } from "@/contract";
import { leafOf, siblingsOf, visibleBranch } from "./tree";

const m = (id: string, parent: string | null, at: number, role: "user" | "assistant" = "user"): Message => ({
  id, conversation_id: "c", parent_id: parent, role, status: "complete", created_at: at, updated_at: at, parts: [], attachments: [],
});
// u1 → a1 ; u1 → a1b (regenerated) → u2 ; u1' (edited sibling of u1) → a3
const all = Object.fromEntries(
  [m("u1", null, 1), m("a1", "u1", 2, "assistant"), m("a1b", "u1", 3, "assistant"), m("u2", "a1b", 4), m("u1e", null, 5), m("a3", "u1e", 6, "assistant")].map((x) => [x.id, x]),
);

describe("tree", () => {
  it("the visible branch is the current leaf and its ancestors, oldest first", () => {
    expect(visibleBranch(all, "u2").map((x) => x.id)).toEqual(["u1", "a1b", "u2"]);
  });
  it("without a current id, follows the newest child at each level", () => {
    expect(visibleBranch(all, null).map((x) => x.id)).toEqual(["u1e", "a3"]);
  });
  it("siblings are ordered by creation and know the position", () => {
    expect(siblingsOf(all, all["a1b"]!)).toEqual({ ids: ["a1", "a1b"], index: 1 });
    expect(siblingsOf(all, all["u1"]!)).toEqual({ ids: ["u1", "u1e"], index: 0 });
  });
  it("the leaf of a subtree follows the newest children", () => {
    expect(leafOf(all, "u1")).toBe("u2");
    expect(leafOf(all, "a1")).toBe("a1");
  });
  it("survives a parent cycle without looping", () => {
    const cyc = { x: m("x", "y", 1), y: m("y", "x", 2) };
    expect(visibleBranch(cyc, "x").length).toBeLessThanOrEqual(2);
  });
});
