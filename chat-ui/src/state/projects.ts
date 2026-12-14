import { useEffect, useRef } from "react";
import { create } from "zustand";
import type { Conversation, Job } from "@/contract";
import { pref, setPref, usePref } from "@/settings/prefs";
import { useDraftChoice } from "./choice";
import { currentRoute, navigate } from "./route";
import { api, useStore } from "./store";
import { windowId } from "./windowId";
import { laneHome, laneSlug } from "./lanes";

/**
 * A project as the chat names it (`Conversation.project`, the host's `named_folder`): `chat/<name>` for a folder a
 * chat's job made under the projects' `chat/` folder, a bare `<id>` for one in the person's own folder (imported, or
 * a routine's). The sidebar groups by these ids, never by a folder's last name: a bare name of a chat's folder does
 * not resolve on the host, and the next job would then make another project.
 */
export type ProjectId = string;

/** The «Chat» section's key in the folded list: chats with no project. No project id starts with `@`. */
export const LOOSE = "@chat";

/**
 * A job's folder as a project id: `…/chat/<name>` → `chat/<name>`, anything else its last name. A worktree lane
 * (`<home>/.worktrees/<slug>`) is named as the host's git names it: `chat/<name>/.worktrees/<slug>`, or
 * `<owner>/<name>/.worktrees/<slug>` in the person's own folder (state/lanes.ts).
 */
export function projectIdOfDir(dir: string): ProjectId | null {
  const parts = dir.split("/").filter(Boolean);
  const name = parts.at(-1);
  if (!name) return null;
  if (parts.at(-2) === ".worktrees" && parts.length >= 4) {
    const [home, parent] = [parts.at(-3)!, parts.at(-4)!];
    const root = parent === "chat" || /^[0-9a-f]{24}$/.test(parent) ? `${parent}/${home}` : home;
    return `${root}/.worktrees/${name}`;
  }
  return parts.at(-2) === "chat" ? `chat/${name}` : name;
}

/** Each chat's project as its newest job worked in it, with that folder's absolute path. */
export function jobProjects(jobs: Job[]): Record<string, { id: ProjectId; dir: string }> {
  const newest: Record<string, Job> = {};
  for (const j of jobs) {
    const was = newest[j.conversation_id];
    if (!was || j.started_at > was.started_at) newest[j.conversation_id] = j;
  }
  const out: Record<string, { id: ProjectId; dir: string }> = {};
  for (const [chat, j] of Object.entries(newest)) {
    const id = projectIdOfDir(j.project_dir);
    if (id) out[chat] = { id, dir: j.project_dir };
  }
  return out;
}

/**
 * The project a chat belongs to: the one it names, a stored fact (Giuseppe 2026-12-10, option A): the composer's
 * chip, a move, or the folder its job made (the host writes it then). Never inferred from its jobs: a chat the
 * person moved to «Chat» stays there, and its next job makes a new folder (`choose_folder`). None: «Chat».
 */
export function chatProject(c: Pick<Conversation, "project">): ProjectId | null {
  return c.project?.trim() || null;
}

/** A folder's name made readable: `chat/write-a-snake-game-ab12cd` → «Write a snake game». */
export function readableName(id: ProjectId): string {
  const last = id.split("/").filter(Boolean).pop() ?? id;
  const bare = id.startsWith("chat/") ? last.replace(/-[0-9a-f]{6}$/, "") : last;
  const words = bare.replace(/[-_]+/g, " ").trim();
  return words ? words[0]!.toUpperCase() + words.slice(1) : last;
}

/** The name a project shows: the person's own (Rename), else the host's, else the folder's made readable. */
export function projectLabel(id: ProjectId, renamed: Record<string, string>, host: Record<string, string>): string {
  // A worktree lane: its project's name, then the lane's folder (its branch's name, made a folder name).
  const home = laneHome(id);
  if (home) return `${projectLabel(home, renamed, host)} › ${laneSlug(id)}`;
  return renamed[id]?.trim() || host[id]?.trim() || readableName(id);
}

// --- The host's projects ---------------------------------------------------------------------------------

type HostProjects = {
  /** id → the name the host gives (an import's own name; a chat project's readable name). */
  names: Record<string, string>;
  /** id → the request a job made the project for (the sidebar's tip: a project has a short name, 2026-12-10). */
  requests?: Record<string, string>;
  /**
   * Every project the host lists: the person's own (imported or made by Arc in their folder) and the folders Arc's
   * chat jobs made (`chat/…`). Each shows even with no chat: a project leaves the list only when the person deletes
   * it, never because its last chat moved to «Chat» (rc.18, as Claude desktop and Hermes).
   */
  owned: ProjectId[];
  /** Folders of chat projects, from the jobs read: for «Show in Finder». */
  dirs: Record<string, string>;
  /** Each chat's newest job's project. */
  jobs: Record<string, { id: ProjectId; dir: string }>;
  /** The host's list and the jobs have each been read once (or failed to be): which projects exist is known. */
  listed?: boolean;
  jobsRead?: boolean;
};

export const useHostProjects = create<HostProjects>(() => ({ names: {}, owned: [], dirs: {}, jobs: {} }));

/** The host's project list (`/projects/choices`, as the composer reads it). A failure keeps what was known. */
export async function refreshProjects(): Promise<void> {
  try {
    const r = await api().host().request<{ projects?: { project_id?: unknown; name?: unknown; request?: unknown }[] }>("GET", "/projects/choices", undefined, { "X-Earendel-Window": windowId() });
    const names: Record<string, string> = {};
    const requests: Record<string, string> = {};
    const owned: ProjectId[] = [];
    for (const p of r.projects ?? []) {
      if (typeof p.project_id !== "string" || !p.project_id) continue;
      // A name that is only the folder's (a chat project before readable names): the folder made readable is better.
      const folder = p.project_id.split("/").pop();
      if (typeof p.name === "string" && p.name.trim() && p.name !== p.project_id && p.name !== folder) names[p.project_id] = p.name;
      if (typeof p.request === "string" && p.request.trim()) requests[p.project_id] = p.request.trim();
      if (!p.project_id.includes("/") || /^chat\/[^/]+$/.test(p.project_id)) owned.push(p.project_id);
    }
    useHostProjects.setState({ names, requests, owned, listed: true });
  } catch {
    // No list (an older host, the host restarting): names fall back to the folders'.
    useHostProjects.setState({ listed: true });
  }
}

/** Records the jobs read (the host's list with this window's on top): each chat's project and the folders. */
export function noteJobs(jobs: Job[]) {
  const per = jobProjects(jobs);
  const dirs = { ...useHostProjects.getState().dirs };
  for (const j of Object.values(per)) dirs[j.id] = j.dir;
  useHostProjects.setState({ jobs: per, dirs, jobsRead: true });
}

/**
 * Keeps the host's projects and each chat's job project current: read when the list mounts and when a job starts
 * or ends here. A reload keeps only the running jobs in the store, so the store alone would lose finished chats'
 * projects.
 */
export function useProjectsSync() {
  const held = useStore((s) => s.app.jobs);
  const running = Object.values(held)
    .filter((j) => j.status === "running")
    .map((j) => j.id)
    .sort()
    .join(",");
  useEffect(() => {
    let live = true;
    void refreshProjects();
    Promise.resolve()
      .then(() => api().jobs())
      .then((r) => {
        if (!live) return;
        const byId = new Map(r.jobs.map((j) => [j.id, j]));
        for (const j of Object.values(useStore.getState().app.jobs)) byId.set(j.id, j);
        noteJobs([...byId.values()]);
      })
      .catch(() => live && noteJobs(Object.values(useStore.getState().app.jobs)));
    return () => {
      live = false;
    };
  }, [running]);
}

// --- The person's arrangement: order, names, folded (their settings) -----------------------------------

const LIMIT = 200;

/**
 * The projects in the order Hermes' overview gives them (projects/model.ts): the active project first, then the
 * person's own projects (an added folder: a bare id) before those Arc's jobs made (`chat/…`), then those with chats
 * before empty ones, then the newest activity, then the name. A dragged or moved order (`saved`) wins: a project
 * it does not hold goes above it when it has chats, below it when it is empty.
 */
export function orderProjects(
  ids: ProjectId[],
  saved: string[],
  latest: (id: ProjectId) => number,
  active: ProjectId | null = null,
  name: (id: ProjectId) => string = (id) => id,
): ProjectId[] {
  const rank = (id: ProjectId) => [id === active ? 0 : 1, id.includes("/") ? 1 : 0, latest(id) > 0 ? 0 : 1];
  const hermes = (a: ProjectId, b: ProjectId) => {
    const [x, y] = [rank(a), rank(b)];
    for (let i = 0; i < x.length; i++) if (x[i] !== y[i]) return x[i]! - y[i]!;
    return latest(b) - latest(a) || name(a).localeCompare(name(b), undefined, { numeric: true, sensitivity: "base" });
  };
  const placed = saved.filter((id) => ids.includes(id));
  const fresh = ids.filter((id) => !placed.includes(id)).sort(hermes);
  if (!placed.length) return fresh;
  return [...fresh.filter((id) => latest(id) > 0), ...placed, ...fresh.filter((id) => latest(id) <= 0)];
}

const saveOrder = (ids: ProjectId[]) => setPref("EarendelProjectOrder", ids.slice(0, LIMIT));

/** Move up or down: the order shown, with `id` one place earlier or later, becomes the person's. */
export function moveProject(shown: ProjectId[], id: ProjectId, by: -1 | 1): boolean {
  const at = shown.indexOf(id);
  const to = at + by;
  if (at < 0 || to < 0 || to >= shown.length) return false;
  const next = [...shown];
  next.splice(at, 1);
  next.splice(to, 0, id);
  return saveOrder(next);
}

/** A drag (as Hermes' project overview): `id` put just before or after `target`; the order shown becomes the person's. */
export function placeProject(shown: ProjectId[], id: ProjectId, target: ProjectId, after: boolean): boolean {
  if (id === target || !shown.includes(id) || !shown.includes(target)) return false;
  const next = shown.filter((p) => p !== id);
  next.splice(next.indexOf(target) + (after ? 1 : 0), 0, id);
  return saveOrder(next);
}

/** Sort A to Z by the names shown, as Finder sorts («web 9» before «web 10»). */
export function sortProjects(shown: ProjectId[], label: (id: ProjectId) => string): boolean {
  return saveOrder([...shown].sort((a, b) => label(a).localeCompare(label(b), undefined, { numeric: true, sensitivity: "base" })));
}

/** Rename: the name shown only, never the folder on disk. An empty name goes back to the host's. */
export function renameProject(id: ProjectId, name: string): boolean {
  const names = { ...pref("EarendelProjectNames") };
  const v = name.trim().slice(0, 64);
  if (v) names[id] = v;
  else delete names[id];
  return setPref("EarendelProjectNames", names);
}

export const useRenamed = () => usePref("EarendelProjectNames");
export const useProjectOrder = () => usePref("EarendelProjectOrder");
export const useFoldedProjects = () => usePref("EarendelProjectsFolded");

/** Fold or unfold one section (a project id, or LOOSE for «Chat»). */
export function toggleProject(key: string): boolean {
  const folded = pref("EarendelProjectsFolded");
  return setPref("EarendelProjectsFolded", folded.includes(key) ? folded.filter((k) => k !== key) : [...folded, key].slice(0, LIMIT));
}

/** Collapse all: every section shown; Expand all: none. */
export const foldAll = (keys: string[]) => setPref("EarendelProjectsFolded", keys.slice(0, LIMIT));
export const unfoldAll = () => setPref("EarendelProjectsFolded", []);

// --- The entered project (Hermes' project switcher) --------------------------------------------------------

/**
 * The project the list has «entered» (Hermes: clicking a project's name): the list then shows only its chats, with
 * «All projects» to go back. A project id, LOOSE for «Chat», or null: every project.
 */
const ENTERED_KEY = "earendel.project-entered";
const ACTIVE_KEY = "earendel.project-active";
const stored = (key: string) => {
  try {
    return localStorage.getItem(key) || null;
  } catch {
    return null;
  }
};
const store = (key: string, v: string | null) => {
  try {
    if (v) localStorage.setItem(key, v);
    else localStorage.removeItem(key);
  } catch {
    // No storage: kept while the window lives.
  }
};
/** Kept in this window's storage across restarts, as Hermes keeps its project scope (`hermes.desktop.projectScope`). */
export const useEntered = create<{ id: string | null; active: ProjectId | null }>(() => ({ id: stored(ENTERED_KEY), active: stored(ACTIVE_KEY) }));
/**
 * Enters a project. As Hermes, entering one of the person's own projects (an added folder: a bare id) makes it the
 * active project, which the overview lists first.
 */
export function enterProject(key: string) {
  const active = key !== LOOSE && !key.includes("/") ? key : useEntered.getState().active;
  store(ENTERED_KEY, key);
  store(ACTIVE_KEY, active);
  useEntered.setState({ id: key, active });
  // As Hermes (onEnterProject): a new chat on screen moves into the project entered; an open chat stays as it is.
  if (!currentRoute()) useDraftChoice.setState({ project: key === LOOSE ? null : key });
}
export function leaveProject() {
  store(ENTERED_KEY, null);
  useEntered.setState({ id: null });
}

/**
 * Hermes' upkeep of the entered project (sidebar/index.tsx): once the chats and projects are read, a project that
 * is gone (its chats moved, archived or deleted) sends the list back to all projects; and each time a project is
 * entered, a restart included, a new chat on screen starts in it (followEnteredProjectCwd). `shown` is the entered
 * project when the list has it, else null; `byProject` is false while the list is grouped by date.
 */
export function useEnteredUpkeep(shown: string | null, byProject: boolean) {
  const entered = useEntered((s) => s.id);
  const ready = useStore((s) => s.boot === "ready");
  const known = useHostProjects((s) => !!s.listed && !!s.jobsRead);
  useEffect(() => {
    if (entered && byProject && ready && known && !shown) leaveProject();
  }, [entered, byProject, ready, known, shown]);
  const followed = useRef<string | null>(null);
  useEffect(() => {
    if (shown === followed.current) return;
    followed.current = shown;
    if (shown && !currentRoute()) useDraftChoice.setState({ project: shown === LOOSE ? null : shown });
  }, [shown]);
}

// --- New chat in a project ------------------------------------------------------------------------------

/** A new chat in `project` (null: no project): the composer's draft starts there, and the new chat is shown. */
export function newChatIn(project: ProjectId | null) {
  useDraftChoice.setState({ project });
  navigate(null);
}

/**
 * The new-chat button and shortcut: a new chat in the project of the chat on screen (its own, or its job's), so a
 * chat started from a project's chat stays in that project; from any other place, a chat with no project.
 */
export function newChatHere() {
  const id = currentRoute();
  const s = useStore.getState();
  const conv = id ? (s.conv?.conversation.id === id ? s.conv.conversation : s.app.conversations[id]) : undefined;
  if (!id) {
    // Already the new chat: inside an entered project it goes there (Hermes' scope); else its draft stays as it is.
    const entered = useEntered.getState().id;
    if (entered) useDraftChoice.setState({ project: entered === LOOSE ? null : entered });
    return navigate(null);
  }
  newChatIn(conv ? chatProject(conv) : null);
}

/** The name each project shows, following renames and the host's list: one function for the sidebar, the composer
 *  chip and the chat's header, so a rename shows everywhere. */
export function useProjectName(): (id: ProjectId) => string {
  const renamed = useRenamed();
  const host = useHostProjects((s) => s.names);
  return (id) => projectLabel(id, renamed, host);
}

/** A job's project as the sidebar names it (the folder it worked in), else the host's folder name. */
export function useJobProjectName(job: { project: string; project_dir?: string | null } | undefined): string {
  const name = useProjectName();
  const id = job?.project_dir ? projectIdOfDir(job.project_dir) : null;
  return id ? name(id) : (job?.project ?? "");
}
