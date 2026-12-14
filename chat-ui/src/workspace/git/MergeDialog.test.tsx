import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { ApiError } from "@/api/client";
import { git } from "./api";
import { MergeDialog } from "./MergeDialog";
import { resetGit } from "./store";

vi.mock("./api", () => ({ git: { merge: vi.fn(), status: vi.fn(() => Promise.resolve(null)), worktrees: vi.fn(() => Promise.resolve(null)) } }));
const api = vi.mocked(git);

beforeEach(() => {
  resetGit();
  vi.clearAllMocks();
});
afterEach(cleanup);

describe("MergeDialog", () => {
  it("merges the lane and says where, keeping the lane", async () => {
    api.merge.mockResolvedValue({ branch: "main", commit: "abc1234" });
    const onMerged = vi.fn();
    render(<MergeDialog project="chat/site/.worktrees/feat" branch="feat" target="main" onClose={() => {}} onMerged={onMerged} />);
    expect(screen.getByText(/committed work of feat into main/)).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "Merge" }));
    expect(await screen.findByText(/Merged into main/)).toBeTruthy();
    expect(api.merge).toHaveBeenCalledWith({ project: "chat/site/.worktrees/feat" });
    expect(onMerged).toHaveBeenCalledWith("main");
  });

  it("shows the files of a conflict and merges nothing", async () => {
    api.merge.mockRejectedValue(new ApiError(409, "merge_conflict", "x", { error: { code: "merge_conflict", message: "x", paths: ["app.js", "src/a.ts"] } }));
    render(<MergeDialog project="chat/site/.worktrees/feat" branch="feat" target="main" onClose={() => {}} />);
    fireEvent.click(screen.getByRole("button", { name: "Merge" }));
    expect(await screen.findByText(/changed on both sides/)).toBeTruthy();
    expect(screen.getByText("app.js")).toBeTruthy();
    expect(screen.getByText("src/a.ts")).toBeTruthy();
    expect(screen.getByRole("button", { name: "Merge" })).toBeTruthy();
  });

  it("asks to commit first when the lane has uncommitted changes", async () => {
    api.merge.mockRejectedValue(new ApiError(409, "uncommitted", "x", { error: { code: "uncommitted", message: "x" } }));
    render(<MergeDialog project="chat/site/.worktrees/feat" branch="feat" target="main" onClose={() => {}} />);
    fireEvent.click(screen.getByRole("button", { name: "Merge" }));
    expect(await screen.findByText("Commit the changes here first, then merge.")).toBeTruthy();
  });
});
