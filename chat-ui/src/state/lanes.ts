import { create } from "zustand";

/**
 * Worktree lanes in the sidebar (contract 1.61.0, §4.9). The host's git names a folder by its path under
 * Projects: a lane is its home project's folder, then `/.worktrees/<slug>`. An added project is
 * `<owner>/progetto-<hex>` there, while the sidebar and the composer name it bare (`progetto-<hex>`, as
 * `/projects/choices` lists it and the runner resolves it under the person's own folder). A lane keeps the
 * host's form: the runner resolves a name with a `/` from the projects folder.
 */
const MARK = "/.worktrees/";
/** The person's own folder under Projects: the first 24 hex of a sha256 (developer_sessions `owner_folder`). */
const OWNED = /^[0-9a-f]{24}\/([^/]+)$/;

/** True for a lane's id (a chat's `project`, a job's folder made an id). */
export const isLane = (id: string | null | undefined): id is string => !!id && id.indexOf(MARK) > 0;

/** A project id as the sidebar names it: an added project's `<owner>/progetto-x` is `progetto-x`. */
export function sidebarId(id: string): string {
  const m = OWNED.exec(id);
  return m ? m[1]! : id;
}

/** The project a lane belongs to, as the sidebar names it; null when `id` is not a lane. */
export function laneHome(id: string | null | undefined): string | null {
  if (!isLane(id)) return null;
  return sidebarId(id.slice(0, id.indexOf(MARK)));
}

/** The sidebar section of a project id: a lane's home, else the project itself. */
export const sectionOf = (id: string) => laneHome(id) ?? sidebarId(id);

/** The id a chat names for a folder the host's git gave: a lane as it is, a project as the sidebar names it. */
export const chatId = (gitId: string) => (isLane(gitId) ? gitId : sidebarId(gitId));

/** A lane's folder name (its slug), shown until git says its branch. */
export const laneSlug = (id: string) => id.slice(id.lastIndexOf("/") + 1);

// --- Lanes the person hid (Hermes' «just hide the lane»: it stays on disk) ----------------------------------

const HIDDEN_KEY = "earendel.lanes-hidden";
const read = (): string[] => {
  try {
    const v: unknown = JSON.parse(localStorage.getItem(HIDDEN_KEY) ?? "[]");
    return Array.isArray(v) ? v.filter((x): x is string => typeof x === "string") : [];
  } catch {
    return [];
  }
};
const write = (ids: string[]) => {
  try {
    localStorage.setItem(HIDDEN_KEY, JSON.stringify(ids));
  } catch {
    // No storage: hidden while the window lives.
  }
};

/** Kept in this window's storage, as the entered project is: a lane hidden here is not a setting of the Mac. */
export const useHiddenLanes = create<{ ids: string[] }>(() => ({ ids: read() }));

export function hideLane(id: string) {
  const ids = [...new Set([...useHiddenLanes.getState().ids, id])].slice(-200);
  write(ids);
  useHiddenLanes.setState({ ids });
}

export function showLane(id: string) {
  const ids = useHiddenLanes.getState().ids.filter((x) => x !== id);
  write(ids);
  useHiddenLanes.setState({ ids });
}
