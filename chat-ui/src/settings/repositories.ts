import { arr, obj, str } from "./host";

// Settings › Workspace › Repository: the git repositories under the chosen folders. The host walks them as today's
// WorkspaceSettings.repositories did (three folders down, skipping the excludes and hidden folders, at most 200),
// from its own /preferences: host-workspace's `GET /workspace/repositories` (the coordinator, 2026-12-04).

export const REPOSITORIES_PATH = "/workspace/repositories";
/** Today's limit of the walk; the host says when it stopped there (`truncated`). */
export const REPOSITORY_LIMIT = 200;

export type Repository = { name: string; path: string };
export type Repositories = { roots: string[]; repositories: Repository[]; truncated: boolean };

/** The host's answer; an entry without a name and a path is left out. */
export function parseRepositories(v: unknown): Repositories | null {
  const o = obj(v);
  if (!Array.isArray(o.repositories)) return null;
  const repositories = arr(o.repositories).flatMap((r): Repository[] => {
    const name = str(obj(r).name);
    const path = str(obj(r).path);
    return name && path ? [{ name, path }] : [];
  });
  return { roots: arr(o.roots).filter((r): r is string => typeof r === "string"), repositories, truncated: o.truncated === true };
}
