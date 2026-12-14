import type { AddWorktree, GitBaseBranches, GitBranches, GitCommit, GitDone, GitStatus, GitWorktrees, MergeWorktree, RemoveWorktree, SwitchBranch, WorktreeOpened } from "@/contract";
import { api } from "@/state/store";

/**
 * Git in the project folders (contract 1.61.0, chat-protocol §4.9). A read names the folder by its
 * project id or by the conversation whose next job works there; a change names the project. A refusal
 * throws the client's `ApiError`, whose `code` is the host's (`worktree_dirty`, `main_worktree`,
 * `git_refused`, `project_busy`, `git_missing`, the merge's and a person's repository's own).
 */
export type GitRead = { project?: string; conversation?: string };

const q = ({ project, conversation }: GitRead) => {
  const p = new URLSearchParams();
  if (project) p.set("project", project);
  else if (conversation) p.set("conversation", conversation);
  const s = p.toString();
  return s ? "?" + s : "";
};

export const git = {
  status: (r: GitRead) => api().request<GitStatus>("GET", `/git/status${q(r)}`),
  /** The main checkout first. */
  worktrees: (r: GitRead) => api().request<GitWorktrees>("GET", `/git/worktrees${q(r)}`),
  /** Local heads, then remote-tracking refs with no local branch, newest first («Open an existing branch»). */
  branches: (r: GitRead) => api().request<GitBranches>("GET", `/git/branches${q(r)}`),
  /** Local and remote-tracking refs, newest first, the default flagged (the base picker). */
  baseBranches: (r: GitRead) => api().request<GitBaseBranches>("GET", `/git/base-branches${q(r)}`),
  /** A new lane (or an existing branch's): a folder that is not a repository is made one first. */
  addWorktree: (b: AddWorktree) => api().request<WorktreeOpened>("POST", "/git/worktree", b),
  /** The branch stays. Dirty without `force`: 409 `worktree_dirty`. */
  removeWorktree: (b: RemoveWorktree) => api().request<GitDone>("POST", "/git/worktree/remove", b),
  switchBranch: (b: SwitchBranch) => api().request<GitDone>("POST", "/git/switch", b),
  /** Everything is committed when nothing is staged. */
  commit: (b: GitCommit) => api().request<GitDone>("POST", "/git/commit", b),
  /**
   * «Merge into main»: the lane's branch into the branch of the folder it came from, offline. Refused,
   * touching nothing: `uncommitted`, `target_dirty`, `merge_conflict` (the files in `error.paths`).
   */
  merge: (b: MergeWorktree) => api().request<GitDone>("POST", "/git/merge", b),
};
