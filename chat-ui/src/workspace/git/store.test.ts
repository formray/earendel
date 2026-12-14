import { beforeEach, describe, expect, it, vi } from "vitest";
import type { GitStatus } from "@/contract";
import { ApiError } from "@/api/client";
import { git } from "./api";
import { closeWorktreeDialog, folderKey, laneOpened, onLaneOpened, openBranch, openWorktreeDialog, refreshStatus, removeLane, resetGit, startWork, useGit } from "./store";

vi.mock("./api", () => ({
  git: {
    status: vi.fn(),
    worktrees: vi.fn(() => Promise.resolve({ worktrees: [] })),
    branches: vi.fn(),
    baseBranches: vi.fn(),
    addWorktree: vi.fn(),
    removeWorktree: vi.fn(() => Promise.resolve({})),
    switchBranch: vi.fn(() => Promise.resolve({})),
    commit: vi.fn(() => Promise.resolve({})),
  },
}));
const api = vi.mocked(git);

const status = (over: Partial<GitStatus> = {}): GitStatus => ({
  repo: true,
  git_missing: false,
  project: "chat/site",
  main_project: "chat/site",
  lane: false,
  branch: "main",
  default_branch: "main",
  detached: false,
  ahead: 0,
  behind: 0,
  staged: 0,
  unstaged: 0,
  untracked: 0,
  conflicted: 0,
  changed: 0,
  added: 0,
  removed: 0,
  files: [],
  ...over,
});

beforeEach(() => {
  resetGit();
  vi.clearAllMocks();
});

describe("useGit", () => {
  it("keys a folder by its project, or by the conversation when only that is known", () => {
    expect(folderKey({ project: "chat/site" })).toBe("chat/site");
    expect(folderKey({ conversation: "c1" })).toBe("c:c1");
    expect(folderKey({})).toBe("");
  });

  it("reads a status by conversation, and drops an older answer that lands after a newer one", async () => {
    let first!: (s: GitStatus) => void;
    api.status.mockImplementationOnce(() => new Promise((r) => (first = r))).mockResolvedValueOnce(status({ branch: "new" }));
    const older = refreshStatus("c:c1");
    await refreshStatus("c:c1");
    first(status({ branch: "old" }));
    await older;
    expect(api.status).toHaveBeenCalledWith({ conversation: "c1" });
    expect(useGit.getState().status["c:c1"]?.branch).toBe("new");
  });

  it("opens and closes the one dialog's intent", () => {
    openWorktreeDialog("chat/site", { base: "dev" });
    expect(useGit.getState().dialog).toEqual({ project: "chat/site", base: "dev" });
    closeWorktreeDialog();
    expect(useGit.getState().dialog).toBeNull();
  });

  it("starts work with the branch and its base, and a missing base is none", async () => {
    api.addWorktree.mockResolvedValue({ project: "chat/site/.worktrees/x", path: "/p/x", branch: "x" });
    expect(await startWork("chat/site", { branch: "x", base: "main" })).toEqual({ project: "chat/site/.worktrees/x", path: "/p/x", branch: "x" });
    await startWork("chat/site", { branch: "y" });
    expect(api.addWorktree.mock.calls.map((c) => c[0])).toEqual([
      { project: "chat/site", branch: "x", base: "main" },
      { project: "chat/site", branch: "y", base: null },
    ]);
  });

  it("opens an existing branch by its kind: its worktree, a switch for the default, a worktree otherwise", async () => {
    api.addWorktree.mockResolvedValue({ project: "chat/site/.worktrees/feat", path: "/p/feat", branch: "feat" });
    const there = await openBranch("chat/site", { name: "wip", checked_out: true, is_default: false, is_remote: false, worktree_project: "chat/site/.worktrees/wip" });
    expect(there).toEqual({ project: "chat/site/.worktrees/wip", path: "", branch: "wip" });
    expect(api.addWorktree).not.toHaveBeenCalled();
    await openBranch("chat/site", { name: "main", checked_out: false, is_default: true, is_remote: false });
    expect(api.switchBranch).toHaveBeenCalledWith({ project: "chat/site", branch: "main" });
    await openBranch("chat/site", { name: "origin/feat", checked_out: false, is_default: false, is_remote: true });
    expect(api.addWorktree).toHaveBeenCalledWith({ project: "chat/site", existing_branch: "origin/feat" });
  });

  it("removes a lane and forgets its status; a refusal comes back with the host's code", async () => {
    useGit.setState({ status: { "chat/site/.worktrees/x": status({ project: "chat/site/.worktrees/x" }) } });
    await removeLane("chat/site/.worktrees/x", false);
    expect(api.removeWorktree).toHaveBeenCalledWith({ project: "chat/site/.worktrees/x", force: false });
    expect(useGit.getState().status["chat/site/.worktrees/x"]).toBeUndefined();
    api.removeWorktree.mockRejectedValueOnce(new ApiError(409, "worktree_dirty", ""));
    await expect(removeLane("chat/site/.worktrees/y", false)).rejects.toMatchObject({ code: "worktree_dirty" });
  });

  it("tells every listener of a lane opened, until it unsubscribes", () => {
    const heard = vi.fn();
    const stop = onLaneOpened(heard);
    laneOpened({ project: "p", path: "/p", branch: "b" });
    stop();
    laneOpened({ project: "q", path: "/q", branch: "c" });
    expect(heard).toHaveBeenCalledOnce();
    expect(heard).toHaveBeenCalledWith({ project: "p", path: "/p", branch: "b" });
  });
});
