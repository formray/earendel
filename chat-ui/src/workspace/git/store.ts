import { create } from "zustand";
import type { GitBranch, GitStatus, GitWorktree, WorktreeOpened } from "@/contract";
import { followAppEvents } from "@/state/store";
import { git, type GitRead } from "./api";

/**
 * Git state of the project folders the app shows, and the one «New worktree» dialog (Hermes'
 * `$worktreeDialog`: every entry point publishes its intent here, the dialog is mounted once).
 * Status is read on demand (`refreshStatus`), never polled: callers refresh on events (a turn
 * settles, a tool writes, the window gets focus). Changes throw the client's `ApiError`, whose `code`
 * is the host's (`worktree_dirty`, `main_worktree`, `git_refused`, `project_busy`, `git_missing`).
 */

/** A folder's key: its project id, or `c:<conversation>` when only the conversation is known. */
export const folderKey = ({ project, conversation }: GitRead) => project || (conversation ? `c:${conversation}` : "");
const readOf = (key: string): GitRead => (key.startsWith("c:") ? { conversation: key.slice(2) } : { project: key });

/** What the dialog was opened for: one project (a lane's id included), an optional base, or straight in «Open an existing branch». */
export type WorktreeIntent = { project: string; base?: string; convert?: boolean; pair?: boolean };

type Git = {
  /** By folder key. */
  status: Record<string, GitStatus>;
  /** By folder key: the worktrees of that folder's repository, the main checkout first. */
  worktrees: Record<string, GitWorktree[]>;
  dialog: WorktreeIntent | null;
  refreshStatus: typeof refreshStatus;
  refreshWorktrees: typeof refreshWorktrees;
  openWorktreeDialog: typeof openWorktreeDialog;
  closeWorktreeDialog: typeof closeWorktreeDialog;
  startWork: typeof startWork;
  openBranch: typeof openBranch;
  removeLane: typeof removeLane;
  switchBranch: typeof switchBranch;
  commit: typeof commit;
  merge: typeof merge;
};

export const useGit = create<Git>(() => ({
  status: {},
  worktrees: {},
  dialog: null,
  refreshStatus,
  refreshWorktrees,
  openWorktreeDialog,
  closeWorktreeDialog,
  startWork,
  openBranch,
  removeLane,
  switchBranch,
  commit,
  merge,
}));
const set = useGit.setState;
const get = useGit.getState;

// The last read asked per key: an older answer landing after a newer one is dropped.
const statusAsked: Record<string, number> = {};
const worktreesAsked: Record<string, number> = {};
let asked = 0;

/** Reads a folder's status again. A failure keeps what was shown (the row stays as it was, or hidden). */
export async function refreshStatus(key: string): Promise<GitStatus | null> {
  if (!key) return null;
  const n = (statusAsked[key] = ++asked);
  try {
    const s = await git.status(readOf(key));
    if (s && statusAsked[key] === n) set((g) => ({ status: { ...g.status, [key]: s } }));
    return s;
  } catch {
    return null;
  }
}

export async function refreshWorktrees(key: string): Promise<GitWorktree[] | null> {
  if (!key) return null;
  const n = (worktreesAsked[key] = ++asked);
  try {
    const worktrees = (await git.worktrees(readOf(key)))?.worktrees;
    if (worktrees && worktreesAsked[key] === n) set((g) => ({ worktrees: { ...g.worktrees, [key]: worktrees } }));
    return worktrees ?? null;
  } catch {
    return null;
  }
}

// An undo or redo (this window's or another client's) puts files back without a turn settling: every
// status shown is read again, or the branch row keeps counting files that are gone.
followAppEvents((e) => {
  if (e.type === "job.undone" || e.type === "job.redone") for (const key of Object.keys(get().status)) void refreshStatus(key);
});

/** Every folder shown that belongs to the same repository as `project`: a change there may change them. */
function refreshRepo(project: string) {
  const { status, worktrees } = get();
  const main = Object.values(status).find((s) => s?.project === project)?.main_project;
  const keys = new Set([project]);
  for (const [key, s] of Object.entries(status)) if (s?.project === project || (main && s?.main_project === main)) keys.add(key);
  for (const [key, list] of Object.entries(worktrees)) if (list.some((w) => w.project === project)) keys.add(key);
  for (const key of keys) {
    if (key in status || key === project) void refreshStatus(key);
    if (key in worktrees) void refreshWorktrees(key);
  }
}

/** The folder of a worktree the app already listed, "" when none did. */
const pathOf = (project: string) => Object.values(get().worktrees).flat().find((w) => w.project === project)?.path ?? "";

export function openWorktreeDialog(project: string, o: Omit<WorktreeIntent, "project"> = {}) {
  if (project) set({ dialog: { project, ...o } });
}

export function closeWorktreeDialog() {
  set({ dialog: null });
}

/** «New worktree»: a lane on a new branch named `branch`, cut from `base` (none: the current HEAD). */
export async function startWork(project: string, { branch, base }: { branch: string; base?: string }): Promise<WorktreeOpened> {
  const opened = await git.addWorktree({ project, branch, base: base || null });
  refreshRepo(project);
  return opened;
}

/**
 * «Open an existing branch» (Hermes' convert): a branch checked out somewhere opens that worktree, the
 * default branch is switched to in `project` («switch home»), any other gets a worktree of its own.
 */
export async function openBranch(project: string, branch: GitBranch): Promise<WorktreeOpened> {
  if (branch.worktree_project) return { project: branch.worktree_project, path: pathOf(branch.worktree_project), branch: branch.name };
  if (branch.is_default) {
    await git.switchBranch({ project, branch: branch.name });
    refreshRepo(project);
    return { project, path: pathOf(project), branch: branch.name };
  }
  const opened = await git.addWorktree({ project, existing_branch: branch.name });
  refreshRepo(project);
  return opened;
}

/** `git worktree remove` of a lane; the branch stays. A dirty lane without `force` throws `worktree_dirty`. */
export async function removeLane(project: string, force: boolean) {
  const done = await git.removeWorktree({ project, force });
  const keys = Object.entries(get().worktrees).filter(([, list]) => list.some((w) => w.project === project)).map(([key]) => key);
  set((g) => {
    const status = { ...g.status };
    const worktrees = { ...g.worktrees };
    delete status[project];
    delete worktrees[project];
    return { status, worktrees };
  });
  for (const key of keys) {
    void refreshWorktrees(key);
    void refreshStatus(key);
  }
  return done;
}

export async function switchBranch(project: string, branch: string) {
  const done = await git.switchBranch({ project, branch });
  refreshRepo(project);
  return done;
}

export async function commit(project: string, message: string) {
  const done = await git.commit({ project, message });
  refreshRepo(project);
  return done;
}

/** «Merge into main»: `project`'s branch into the folder it came from; every folder of the repository is read again. */
export async function merge(project: string) {
  const done = await git.merge({ project });
  refreshRepo(project);
  const main = get().status[project]?.main_project;
  if (main && main !== project) refreshRepo(main);
  return done;
}

// Hermes' requestStartWorkSession: whoever opens chats listens, and opens one whose `project` is the lane.
const laneListeners = new Set<(opened: WorktreeOpened) => void>();

/** Called with every lane a person opened from the dialog; returns the unsubscribe. */
export function onLaneOpened(cb: (opened: WorktreeOpened) => void) {
  laneListeners.add(cb);
  return () => void laneListeners.delete(cb);
}

export function laneOpened(opened: WorktreeOpened) {
  for (const cb of laneListeners) cb(opened);
}

/** For tests: the empty state and no listeners. */
export function resetGit() {
  set({ status: {}, worktrees: {}, dialog: null });
  laneListeners.clear();
}
