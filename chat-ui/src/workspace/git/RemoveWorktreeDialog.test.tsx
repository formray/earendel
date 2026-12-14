import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { ApiError } from "@/api/client";
import { git } from "./api";
import { RemoveWorktreeDialog } from "./RemoveWorktreeDialog";
import { resetGit } from "./store";

vi.mock("./api", () => ({ git: { removeWorktree: vi.fn(), status: vi.fn(), worktrees: vi.fn() } }));
const api = vi.mocked(git);
const LANE = "chat/site/.worktrees/x";

beforeEach(() => {
  resetGit();
  vi.clearAllMocks();
});
afterEach(cleanup);

function open() {
  const p = { onHide: vi.fn(), onRemoved: vi.fn(), onClose: vi.fn() };
  render(<RemoveWorktreeDialog project={LANE} {...p} />);
  return p;
}

describe("RemoveWorktreeDialog (Hermes' remove flow)", () => {
  it("removes a clean lane from git and closes", async () => {
    api.removeWorktree.mockResolvedValue({});
    const p = open();
    expect(screen.getByRole("dialog", { name: "Remove worktree" })).toBeTruthy();
    expect(screen.getByText(/deletes the worktree directory; the branch stays/)).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "Remove" }));
    await vi.waitFor(() => expect(p.onClose).toHaveBeenCalled());
    expect(api.removeWorktree).toHaveBeenCalledWith({ project: LANE, force: false });
    expect(p.onRemoved).toHaveBeenCalled();
    expect(p.onHide).not.toHaveBeenCalled();
  });

  it("asks again when the lane is dirty, and Force remove removes it with force", async () => {
    api.removeWorktree.mockRejectedValueOnce(new ApiError(409, "worktree_dirty", "")).mockResolvedValueOnce({});
    const p = open();
    fireEvent.click(screen.getByRole("button", { name: "Remove" }));
    expect(await screen.findByText(/This worktree has uncommitted changes. Force-remove it/)).toBeTruthy();
    expect(p.onClose).not.toHaveBeenCalled();
    fireEvent.click(screen.getByRole("button", { name: "Force remove" }));
    await vi.waitFor(() => expect(p.onClose).toHaveBeenCalled());
    expect(api.removeWorktree.mock.calls.map((c) => c[0])).toEqual([
      { project: LANE, force: false },
      { project: LANE, force: true },
    ]);
  });

  it("hides the lane without git, from either question", async () => {
    let p = open();
    fireEvent.click(screen.getByRole("button", { name: "Hide lane" }));
    expect(p.onHide).toHaveBeenCalled();
    expect(p.onClose).toHaveBeenCalled();
    expect(api.removeWorktree).not.toHaveBeenCalled();

    cleanup();
    api.removeWorktree.mockRejectedValueOnce(new ApiError(409, "worktree_dirty", ""));
    p = open();
    fireEvent.click(screen.getByRole("button", { name: "Remove" }));
    await screen.findByRole("button", { name: "Force remove" });
    fireEvent.click(screen.getByRole("button", { name: "Hide lane" }));
    expect(p.onHide).toHaveBeenCalled();
    expect(api.removeWorktree).toHaveBeenCalledOnce();
  });

  it("says any other refusal and stays open", async () => {
    api.removeWorktree.mockRejectedValue(new ApiError(409, "main_worktree", ""));
    const p = open();
    fireEvent.click(screen.getByRole("button", { name: "Remove" }));
    expect(await screen.findByText("The main checkout cannot be removed.")).toBeTruthy();
    expect(p.onClose).not.toHaveBeenCalled();
  });
});
