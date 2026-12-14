import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { GitStatus, GitWorktree } from "@/contract";
import { git } from "./api";
import { branchTargets, CodingRow, otherWorktrees } from "./CodingRow";
import { resetGit, useGit } from "./store";

vi.mock("./api", () => ({
  git: {
    status: vi.fn(),
    worktrees: vi.fn(),
    switchBranch: vi.fn(() => Promise.resolve({ branch: "main" })),
    commit: vi.fn(() => Promise.resolve({ commit: "abc123" })),
  },
}));
const api = vi.mocked(git);

const status = (over: Partial<GitStatus> = {}): GitStatus => ({
  repo: true,
  git_missing: false,
  project: "chat/site/.worktrees/feat",
  main_project: "chat/site",
  lane: true,
  branch: "feat",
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
const tree = (project: string, branch: string | null, o: Partial<GitWorktree> = {}): GitWorktree => ({ project, path: "/p/" + project, branch, detached: false, is_main: false, ...o });
const WORKTREES = [tree("chat/site", "main", { is_main: true }), tree("chat/site/.worktrees/feat", "feat"), tree("chat/site/.worktrees/fix", "fix"), tree("chat/site/.worktrees/old", null, { detached: true })];

const press = (el: Element) => fireEvent.pointerDown(el, { button: 0, ctrlKey: false, pointerType: "mouse" });
const choose = (item: Element) => {
  press(item);
  fireEvent.pointerUp(item, { button: 0, pointerType: "mouse" });
  fireEvent.click(item);
};

beforeEach(() => {
  resetGit();
  vi.clearAllMocks();
  api.worktrees.mockResolvedValue({ worktrees: WORKTREES });
});
afterEach(cleanup);

async function openMenu() {
  press(await screen.findByRole("button", { name: "Branch actions" }));
  return screen.findByRole("menu");
}

describe("CodingRow (Hermes' coding-row)", () => {
  it("says git is not installed instead of a branch, with no menu", async () => {
    api.status.mockResolvedValue(status({ repo: false, git_missing: true }));
    const { container } = render(<CodingRow project="chat/site" onOpenWorktree={() => {}} />);
    expect(await screen.findByText(/Git is not installed on this Mac/)).toBeTruthy();
    expect(container.querySelector("[data-git-missing]")).toBeTruthy();
    expect(screen.queryByRole("button", { name: "Branch actions" })).toBeNull();
    expect(api.worktrees).not.toHaveBeenCalled();
  });
  it("is hidden for a folder that is not a repository", async () => {
    api.status.mockResolvedValue(status({ repo: false }));
    const { container } = render(<CodingRow conversation="c1" onOpenWorktree={() => {}} />);
    await vi.waitFor(() => expect(useGit.getState().status["c:c1"]).toBeTruthy());
    expect(container.innerHTML).toBe("");
    expect(api.status).toHaveBeenCalledWith({ conversation: "c1" });
    expect(api.worktrees).not.toHaveBeenCalled();
  });

  it("shows the branch, the lines changed and the distance from upstream", async () => {
    api.status.mockResolvedValue(status({ added: 12, removed: 3, ahead: 2, behind: 1 }));
    render(<CodingRow project="chat/site/.worktrees/feat" onOpenWorktree={() => {}} />);
    expect(await screen.findByText("feat")).toBeTruthy();
    expect(screen.getByText("+12")).toBeTruthy();
    expect(screen.getByText("−3")).toBeTruthy();
    expect(screen.getByTitle("2 commits ahead").textContent).toBe("↑2");
    expect(screen.getByTitle("1 commit behind").textContent).toBe("↓1");
  });

  it("says «detached» and counts untracked files when they are the only change", async () => {
    api.status.mockResolvedValue(status({ detached: true, branch: null, untracked: 3 }));
    render(<CodingRow project="chat/site/.worktrees/feat" onOpenWorktree={() => {}} />);
    expect(await screen.findByText("detached")).toBeTruthy();
    expect(screen.getByText("3 untracked")).toBeTruthy();
  });

  it("offers to branch off the current and the default branch, deduped on the default", () => {
    expect(branchTargets(status())).toEqual([{ base: "feat", branch: "feat" }, { base: "main", branch: "main" }]);
    expect(branchTargets(status({ branch: "main" }))).toEqual([{ base: "main", branch: "main" }]);
    expect(branchTargets(status({ detached: true, default_branch: null }))).toEqual([{}]);
    expect(otherWorktrees(status(), WORKTREES).map((w) => w.project)).toEqual(["chat/site", "chat/site/.worktrees/fix"]);
  });

  it("never offers the person's own checkout of a repository added in place: a chat cannot work there", () => {
    const adopted = [tree("", "main", { is_main: true }), tree("u/progetto-1", "earendel/recipes")];
    expect(otherWorktrees(status({ project: "u/progetto-1" }), adopted)).toEqual([]);
  });

  it("its menu: branch off, switch to the default, other worktrees, new worktree, existing branch", async () => {
    api.status.mockResolvedValue(status());
    const jump = vi.fn();
    render(<CodingRow project="chat/site/.worktrees/feat" onOpenWorktree={jump} />);
    await vi.waitFor(() => expect(useGit.getState().worktrees["chat/site/.worktrees/feat"]).toBeTruthy());
    const menu = await openMenu();
    const items = Array.from(menu.querySelectorAll('[role="menuitem"]')).map((i) => i.textContent);
    expect(items).toEqual(["Branch off from feat", "Branch off from main", "Switch to main", "main", "fix", "New worktree", "Open an existing branch", "Commit…", "Merge into main…"]);

    choose(screen.getByRole("menuitem", { name: "Branch off from main" }));
    expect(useGit.getState().dialog).toEqual({ project: "chat/site/.worktrees/feat", base: "main" });

    choose(within(await openMenu(), "fix"));
    expect(jump).toHaveBeenCalledWith("chat/site/.worktrees/fix");

    choose(within(await openMenu(), "Open an existing branch"));
    expect(useGit.getState().dialog).toEqual({ project: "chat/site/.worktrees/feat", convert: true });

    choose(within(await openMenu(), "Switch to main"));
    await vi.waitFor(() => expect(api.switchBranch).toHaveBeenCalledWith({ project: "chat/site/.worktrees/feat", branch: "main" }));
  });

  it("on the default branch there is one target and no switch; Commit… waits for a change", async () => {
    api.status.mockResolvedValue(status({ branch: "main", lane: false, project: "chat/site" }));
    render(<CodingRow project="chat/site" onOpenWorktree={() => {}} />);
    const menu = await openMenu();
    const items = Array.from(menu.querySelectorAll('[role="menuitem"]'));
    expect(items.map((i) => i.textContent)).toEqual(["Branch off from main", "feat", "fix", "New worktree", "Open an existing branch", "Commit…"]);
    expect(items.at(-1)!.getAttribute("data-disabled")).not.toBeNull();
  });

  it("commits from its small dialog with the message typed", async () => {
    api.status.mockResolvedValue(status({ changed: 2, added: 4 }));
    render(<CodingRow project="chat/site/.worktrees/feat" onOpenWorktree={() => {}} />);
    choose(within(await openMenu(), "Commit…"));
    const box = await screen.findByRole("textbox", { name: "Commit message" });
    fireEvent.change(box, { target: { value: "Add the title" } });
    fireEvent.click(screen.getByRole("button", { name: "Commit" }));
    await vi.waitFor(() => expect(api.commit).toHaveBeenCalledWith({ project: "chat/site/.worktrees/feat", message: "Add the title" }));
    await vi.waitFor(() => expect(screen.queryByRole("textbox", { name: "Commit message" })).toBeNull());
  });

  it("offers «Merge into main» on a lane and on a project worked in place, never on a project of Earendel's own", async () => {
    const items = async () => Array.from((await openMenu()).querySelectorAll('[role="menuitem"]')).map((i) => i.textContent);
    api.status.mockResolvedValue(status({ project: "chat/site", main_project: "chat/site", lane: false, branch: "main" }));
    render(<CodingRow project="chat/site" onOpenWorktree={() => {}} />);
    await vi.waitFor(() => expect(useGit.getState().worktrees["chat/site"]).toBeTruthy());
    expect(await items()).not.toContain("Merge into main…");
    cleanup();
    resetGit();
    api.status.mockResolvedValue(status({ project: "u/progetto-1", main_project: "u/progetto-1", lane: false, branch: "earendel/app" }));
    api.worktrees.mockResolvedValue({ worktrees: [tree("", "main", { is_main: true, path: "/Users/x/app" }), tree("u/progetto-1", "earendel/app")] });
    render(<CodingRow project="u/progetto-1" onOpenWorktree={() => {}} />);
    await vi.waitFor(() => expect(useGit.getState().worktrees["u/progetto-1"]).toBeTruthy());
    expect(await items()).toContain("Merge into main…");
  });
});

function within(menu: HTMLElement, name: string) {
  const item = Array.from(menu.querySelectorAll('[role="menuitem"]')).find((i) => i.textContent === name);
  if (!item) throw new Error("no item " + name);
  return item;
}
