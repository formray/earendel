import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { GitBaseBranches, GitStatus } from "@/contract";
import { git } from "./api";
import { BaseBranchPicker } from "./BaseBranchPicker";
import { resetGit, useGit } from "./store";

vi.mock("./api", () => ({ git: { baseBranches: vi.fn() } }));
const api = vi.mocked(git);

const list = (...names: string[]): GitBaseBranches => ({
  branches: names.map((n) => ({ name: n.replace("*", ""), is_remote: n.startsWith("origin/"), is_default: n.endsWith("*") })),
});

beforeEach(() => {
  resetGit();
  vi.clearAllMocks();
});
afterEach(cleanup);

describe("BaseBranchPicker (Hermes' base-branch-picker)", () => {
  it("fills an empty value with the default branch, and leaves a chosen one", async () => {
    api.baseBranches.mockResolvedValue(list("dev", "main*", "origin/main"));
    const set = vi.fn();
    render(<BaseBranchPicker project="chat/site" value="" onValueChange={set} />);
    await vi.waitFor(() => expect(set).toHaveBeenCalledWith("main"));
    expect(api.baseBranches).toHaveBeenCalledWith({ project: "chat/site" });

    cleanup();
    const kept = vi.fn();
    render(<BaseBranchPicker project="chat/site" value="dev" onValueChange={kept} />);
    await screen.findByRole("button", { name: /branch off\s*dev/ });
    await act(() => Promise.resolve());
    expect(kept).not.toHaveBeenCalled();
  });

  it("ignores a late answer for the project it no longer shows", async () => {
    let late!: (l: GitBaseBranches) => void;
    api.baseBranches.mockImplementationOnce(() => new Promise((r) => (late = r))).mockResolvedValueOnce(list("trunk*"));
    const set = vi.fn();
    const { rerender } = render(<BaseBranchPicker project="chat/old" value="" onValueChange={set} />);
    rerender(<BaseBranchPicker project="chat/new" value="" onValueChange={set} />);
    await vi.waitFor(() => expect(set).toHaveBeenCalledWith("trunk"));
    await act(async () => late(list("stale*")));
    expect(set).not.toHaveBeenCalledWith("stale");
  });

  it("pins the folder's current branch on top and filters the list", async () => {
    api.baseBranches.mockResolvedValue(list("main*", "dev", "feat"));
    useGit.setState({ status: { "chat/site": { project: "chat/site", repo: true, detached: false, branch: "feat" } as GitStatus } });
    render(<BaseBranchPicker project="chat/site" value="main" onValueChange={() => {}} />);
    fireEvent.click(await screen.findByRole("button", { name: /branch off\s*main/ }));
    const names = () => screen.getAllByRole("option").map((o) => o.textContent);
    expect(names()).toEqual(["feat", "main★", "dev"]);
    fireEvent.change(screen.getByRole("textbox", { name: "Search branches…" }), { target: { value: "DE" } });
    expect(names()).toEqual(["dev"]);
  });
});
