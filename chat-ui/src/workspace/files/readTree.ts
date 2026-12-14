import { ApiError } from "@/api/client";
import type { ProjectEntry, ProjectInfo, ProjectTree } from "@/contract";
import { projectName } from "../project";

export type TreeState =
  | { status: "loading" }
  /** The chat has no project folder yet. */
  | { status: "none" }
  | { status: "failed"; httpStatus: number; code: string }
  /** `name`: the host's, else the folder's; `levels[folder]`: the entries of each folder read ("" is the top), in the host's order; `busy`: a job of the chat runs. */
  | { status: "ready"; name: string; dir: string; busy: boolean; truncated: boolean; levels: Record<string, ProjectEntry[]> };

export type TreeRoutes = { info: () => Promise<ProjectInfo>; folder: (path: string) => Promise<ProjectTree> };

const missing = (e: unknown, code?: string) => e instanceof ApiError && e.status === 404 && (!code || e.code === code);

/** The project and each of `folders`, as the host lists them; an open folder gone from disk is empty. */
export async function readProjectTree(routes: TreeRoutes, folders: readonly string[]): Promise<TreeState> {
  const info = await routes.info().catch((e: unknown) => (missing(e, "no_project") ? null : Promise.reject(e)));
  const name = projectName(info);
  if (!info?.dir || !name) return { status: "none" };
  const read = await Promise.all(folders.map((f) => routes.folder(f).catch((e: unknown) => (f && missing(e) ? { path: f, entries: [], truncated: false } : Promise.reject(e)))));
  return {
    status: "ready",
    name,
    dir: info.dir,
    busy: info.busy,
    truncated: read.some((r) => r.truncated),
    levels: Object.fromEntries(folders.map((f, i) => [f, read[i]!.entries])),
  };
}
