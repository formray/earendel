import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { ApiError } from "@/api/client";
import type { GitBranch } from "@/contract";
import { git } from "./api";
import { onLaneOpened, openWorktreeDialog, resetGit, useGit } from "./store";
import { branchAction, WorktreeDialog } from "./WorktreeDialog";

vi.mock("./api", () => ({
  git: {
    status: vi.fn(),
    worktrees: vi.fn(() => Promise.resolve({ worktrees: [] })),
    branches: vi.fn(),
    baseBranches: vi.fn(() => Promise.resolve({ branches: [{ name: "main", is_remote: false, is_default: true }] })),
    addWorktree: vi.fn(),
    switchBranch: vi.fn(() => Promise.resolve({ branch: "main" })),
  },
}));
const api = vi.mocked(git);

const branch = (name: string, o: Partial<GitBranch> = {}): GitBranch => ({ name, checked_out: false, is_default: false, is_remote: false, ...o });
const BRANCHES = [
  branch("wip", { checked_out: true, worktree_project: "chat/site/.worktrees/wip" }),
  branch("main", { is_default: true }),
  branch("feat"),
  branch("origin/fix", { is_remote: true }),
];

beforeEach(() => {
  resetGit();
  vi.clearAllMocks();
});
afterEach(cleanup);

describe("WorktreeDialog (Hermes' worktree-dialog)", () => {
  it("is mounted once and shows only while an intent is open", () => {
    render(<WorktreeDialog />);
    expect(screen.queryByRole("dialog")).toBeNull();
    act(() => openWorktreeDialog("chat/site"));
    expect(screen.getByRole("dialog", { name: "New worktree" })).toBeTruthy();
    expect(screen.getByText("Name the branch for this worktree.")).toBeTruthy();
  });

  it("sends {project, branch, base} with the name as a git ref, tells the lane-opened listeners and closes", async () => {
    const opened = { project: "chat/site/.worktrees/my-feature", path: "/p/my-feature", branch: "my-feature" };
    api.addWorktree.mockResolvedValue(opened);
    const heard = vi.fn();
    onLaneOpened(heard);
    render(<WorktreeDialog />);
    act(() => openWorktreeDialog("chat/site", { base: "dev" }));
    const input = screen.getByRole("textbox", { name: "Branch name" });
    fireEvent.change(input, { target: { value: "my feature/" } });
    expect((input as HTMLInputElement).value).toBe("my-feature/");
    fireEvent.keyDown(input, { key: "Enter" });
    await vi.waitFor(() => expect(heard).toHaveBeenCalledWith(opened));
    expect(api.addWorktree).toHaveBeenCalledWith({ project: "chat/site", branch: "my-feature", base: "dev" });
    expect(useGit.getState().dialog).toBeNull();
  });

  it("branches off the default when the caller named no base; the button waits for a name", async () => {
    api.addWorktree.mockResolvedValue({ project: "l", path: "/l", branch: "x" });
    render(<WorktreeDialog />);
    act(() => openWorktreeDialog("chat/site"));
    const create = screen.getByRole("button", { name: "New worktree" }) as HTMLButtonElement;
    expect(create.disabled).toBe(true);
    await screen.findByRole("button", { name: /branch off\s*main/ });
    fireEvent.change(screen.getByRole("textbox", { name: "Branch name" }), { target: { value: "x" } });
    fireEvent.click(create);
    await vi.waitFor(() => expect(api.addWorktree).toHaveBeenCalledWith({ project: "chat/site", branch: "x", base: "main" }));
  });

  it("keeps the dialog open with the host's refusal in words", async () => {
    api.addWorktree.mockRejectedValue(new ApiError(423, "project_busy", ""));
    const heard = vi.fn();
    onLaneOpened(heard);
    render(<WorktreeDialog />);
    act(() => openWorktreeDialog("chat/site", { base: "main" }));
    fireEvent.change(screen.getByRole("textbox", { name: "Branch name" }), { target: { value: "x" } });
    fireEvent.click(screen.getByRole("button", { name: "New worktree" }));
    expect(await screen.findByText("Arc is working in this folder: wait for it to finish, then try again.")).toBeTruthy();
    expect(heard).not.toHaveBeenCalled();
    expect(useGit.getState().dialog).not.toBeNull();
  });

  it("names the action of each branch as Hermes' branchActionLabel does", () => {
    expect(BRANCHES.map(branchAction)).toEqual(["open", "switch home", "new worktree", "track remote"]);
    expect(branchAction(branch("origin/x", { is_remote: true, checked_out: true }))).toBe("open");
  });

  it("opens an existing branch: the row shows its action, and each kind makes its own call", async () => {
    api.branches.mockResolvedValue({ branches: BRANCHES });
    api.addWorktree.mockResolvedValue({ project: "chat/site/.worktrees/feat", path: "/p/feat", branch: "feat" });
    const heard = vi.fn();
    onLaneOpened(heard);
    render(<WorktreeDialog />);
    act(() => openWorktreeDialog("chat/site", { base: "main" }));
    fireEvent.click(screen.getByRole("button", { name: "Open an existing branch" }));
    expect(screen.getByRole("dialog", { name: "Open an existing branch" })).toBeTruthy();
    const rows = await screen.findAllByRole("option");
    expect(rows.map((r) => r.textContent)).toEqual(["wipopen", "mainswitch home", "featnew worktree", "origin/fixtrack remote"]);

    fireEvent.click(rows[0]!);
    await vi.waitFor(() => expect(heard).toHaveBeenLastCalledWith({ project: "chat/site/.worktrees/wip", path: "", branch: "wip" }));
    expect(api.addWorktree).not.toHaveBeenCalled();
    expect(useGit.getState().dialog).toBeNull();

    act(() => openWorktreeDialog("chat/site", { convert: true }));
    fireEvent.click((await screen.findAllByRole("option"))[1]!);
    await vi.waitFor(() => expect(heard).toHaveBeenLastCalledWith({ project: "chat/site", path: "", branch: "main" }));
    expect(api.switchBranch).toHaveBeenCalledWith({ project: "chat/site", branch: "main" });
    expect(useGit.getState().dialog).toBeNull();

    act(() => openWorktreeDialog("chat/site", { convert: true }));
    fireEvent.click((await screen.findAllByRole("option"))[3]!);
    await vi.waitFor(() => expect(api.addWorktree).toHaveBeenCalledWith({ project: "chat/site", existing_branch: "origin/fix" }));
    await vi.waitFor(() => expect(heard).toHaveBeenCalledTimes(3));
    expect(heard).toHaveBeenLastCalledWith({ project: "chat/site/.worktrees/feat", path: "/p/feat", branch: "feat" });
  });
});
