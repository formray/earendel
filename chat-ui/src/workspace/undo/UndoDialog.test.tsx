import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { ApiError } from "@/api/client";
import { useWorkspace } from "../store";
import type { Review } from "../types";
import type { UndoSource } from "./source";
import { UndoDialog } from "./UndoDialog";

const review: Review = {
  project_id: "p1",
  job_id: "j2",
  request: "Add a title",
  files: [{ path: "index.html", status: "modified", diff: "@@ -1 +1 @@\n-a\n+b\n", added: 1, removed: 1, changed_outside: false }],
  restorable: true,
  restorable_skipping: false,
  changed_outside: [],
  history: [],
  redo: null,
} as unknown as Review;

function stub(over: Partial<UndoSource> = {}): UndoSource {
  return {
    review: vi.fn(() => Promise.resolve(review)),
    undo: vi.fn(() => Promise.resolve({ project_id: "p1", job_id: "j2", restored: [{ path: "index.html" }] })),
    redo: vi.fn(() => Promise.resolve({ project_id: "p1", job_id: "j2", redone: ["index.html"] })),
    ...over,
  };
}

describe("UndoDialog (UndoJob.swift) on any source of reviews", () => {
  afterEach(cleanup);

  it("undoes the job the review names, through its source", async () => {
    const source = stub();
    const before = useWorkspace.getState().restores;
    render(<UndoDialog source={source} onClose={() => {}} />);
    fireEvent.click(await screen.findByRole("button", { name: "Undo this job" }));
    expect(await screen.findByRole("button", { name: "Redo" })).toBeTruthy();
    // The box with Redo says what happened, not «Undo this job» again (walk 2026-12-08, C1).
    expect(screen.getByRole("dialog", { name: "Job undone" })).toBeTruthy();
    expect(source.undo).toHaveBeenCalledWith("j2", {});
    // The folder changed: Changes reads the review again.
    expect(useWorkspace.getState().restores).toBe(before + 1);
    fireEvent.click(screen.getByRole("button", { name: "Redo" }));
    await screen.findByText(/^Job redone:/);
    expect(screen.getByRole("dialog", { name: "Job redone" })).toBeTruthy();
    expect(useWorkspace.getState().restores).toBe(before + 2);
  });

  it("undoes earlier jobs: the host's answer names the oldest job undone (UndoJob.swift, G2 §4.7)", async () => {
    const history = [{ job_id: "j2", request: "Add a title", files: ["index.html"] }, { job_id: "j1", request: "Make a page", files: ["index.html"] }];
    const source = stub({
      review: vi.fn(() => Promise.resolve({ ...review, history })),
      undo: vi.fn(() => Promise.resolve({ project_id: "p1", job_id: "j1", undone: [{ job_id: "j2" }, { job_id: "j1" }] })),
    });
    render(<UndoDialog source={source} onClose={() => {}} />);
    fireEvent.click(await screen.findByRole("button", { name: "Earlier jobs…" }));
    fireEvent.click(screen.getByRole("button", { name: "Undo these jobs" }));
    expect(await screen.findByText("2 jobs undone, from the most recent.")).toBeTruthy();
    expect(screen.getByRole("dialog", { name: "Jobs undone" })).toBeTruthy();
    expect(source.undo).toHaveBeenCalledWith("j2", { through_job_id: "j1" });
  });

  it("never offers a redo after a mismatched undo receipt", async () => {
    const source = stub({ undo: async () => ({ project_id: "other", job_id: "j2", restored: [] }) });
    render(<UndoDialog source={source} onClose={() => {}} />);
    fireEvent.click(await screen.findByRole("button", { name: "Undo this job" }));
    await screen.findByText(/did not confirm the result/);
    expect(screen.queryByRole("button", { name: "Redo" })).toBeNull();
  });

  it("says a refusal in words from the reason the host sent in its body (the projects routes)", async () => {
    const source = stub({ review: () => Promise.reject(new ApiError(409, "http_409", "", { reason: "project_busy" })) });
    render(<UndoDialog source={source} onClose={() => {}} />);
    expect(await screen.findByText("Arc is working on this project: wait for it to finish, then try again.")).toBeTruthy();
    expect(screen.getByRole("dialog", { name: "Undo this job" })).toBeTruthy();
  });
});
