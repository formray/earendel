import { beforeEach, describe, expect, it, vi } from "vitest";
import type { ChatApi } from "@/api/client";
import { useStore } from "@/state/store";
import { git } from "./api";

let request: ReturnType<typeof vi.fn>;
beforeEach(() => {
  request = vi.fn(() => Promise.resolve({}));
  useStore.setState({ api: { request } as unknown as ChatApi });
});

describe("git api (contract 1.61.0, §4.9)", () => {
  it("reads by project, or by conversation when no project is named", async () => {
    await git.status({ project: "chat/site/.worktrees/x" });
    await git.worktrees({ conversation: "c1" });
    await git.branches({ project: "chat/site", conversation: "c1" });
    await git.baseBranches({ project: "chat/site" });
    expect(request.mock.calls).toEqual([
      ["GET", "/git/status?project=chat%2Fsite%2F.worktrees%2Fx"],
      ["GET", "/git/worktrees?conversation=c1"],
      ["GET", "/git/branches?project=chat%2Fsite"],
      ["GET", "/git/base-branches?project=chat%2Fsite"],
    ]);
  });

  it("sends each change to its route with its body", async () => {
    await git.addWorktree({ project: "chat/site", branch: "x", base: "main" });
    await git.removeWorktree({ project: "chat/site/.worktrees/x", force: true });
    await git.switchBranch({ project: "chat/site", branch: "main" });
    await git.commit({ project: "chat/site", message: "Add" });
    expect(request.mock.calls).toEqual([
      ["POST", "/git/worktree", { project: "chat/site", branch: "x", base: "main" }],
      ["POST", "/git/worktree/remove", { project: "chat/site/.worktrees/x", force: true }],
      ["POST", "/git/switch", { project: "chat/site", branch: "main" }],
      ["POST", "/git/commit", { project: "chat/site", message: "Add" }],
    ]);
  });
});
