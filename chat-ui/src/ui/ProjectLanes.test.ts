import { describe, expect, it } from "vitest";
import type { Conversation, GitWorktree } from "@/contract";
import { homeBranch, lanesOf } from "./ProjectLanes";

const OWNER = "25bf8e1a2393f1108d37029b";
const tree = (project: string, branch: string | null, o: Partial<GitWorktree> = {}): GitWorktree => ({ project, path: "/p/" + project, branch, detached: false, is_main: false, ...o });
const chat = (id: string) => ({ id }) as Conversation;

describe("a project's lanes in the sidebar", () => {
  const trees = [tree("chat/site", "main", { is_main: true }), tree("chat/site/.worktrees/a", "a"), tree("chat/site/.worktrees/b", "b")];

  it("lists git's lanes, then any a chat still names, never the project's own folder", () => {
    const lanes = lanesOf("chat/site", trees, { "chat/site/.worktrees/gone": [chat("c1")] }, []);
    expect(lanes.map((l) => l.id)).toEqual(["chat/site/.worktrees/a", "chat/site/.worktrees/b", "chat/site/.worktrees/gone"]);
    expect(lanes[2]!.tree).toBeUndefined();
  });

  it("leaves out a hidden lane unless a chat works in it", () => {
    const lanes = lanesOf("chat/site", trees, { "chat/site/.worktrees/b": [chat("c1")] }, ["chat/site/.worktrees/a", "chat/site/.worktrees/b"]);
    expect(lanes.map((l) => l.id)).toEqual(["chat/site/.worktrees/b"]);
  });

  it("finds an added project's lanes by its owner-folder ids and merges them into the project's branch", () => {
    const added = [tree("", "main", { is_main: true, path: "/Users/x/notes" }), tree(`${OWNER}/progetto-5a35`, "earendel/notes"), tree(`${OWNER}/progetto-5a35/.worktrees/try`, "earendel/try")];
    expect(lanesOf("progetto-5a35", added, {}, []).map((l) => l.id)).toEqual([`${OWNER}/progetto-5a35/.worktrees/try`]);
    expect(homeBranch("progetto-5a35", added)).toBe("earendel/notes");
    expect(homeBranch("chat/site", trees)).toBe("main");
    expect(homeBranch("chat/site", undefined)).toBeNull();
  });
});
