import type { ProjectInfo } from "@/contract";

/** The project's name as the host gives it, else its folder's; null while the chat has no folder on disk. */
export function projectName(info: ProjectInfo | null): string | null {
  if (!info?.dir || !info.exists) return null;
  return info.name?.trim() || info.dir.split("/").pop() || info.dir;
}

/**
 * The status bar's project (WorkspaceViews.swift `statusProject`): the host's project for the chat,
 * else the one its newest job worked in. Empty names count as none.
 */
export const statusProject = (info: ProjectInfo | null, jobProject: string | undefined): string | null => projectName(info) ?? (jobProject?.trim() || null);
