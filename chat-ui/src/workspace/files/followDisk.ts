import type { ProjectFile } from "@/contract";
import type { DocState } from "./useDocument";

export type OpenDoc = Extract<DocState, { status: "open" }>;

/**
 * The open file after reading it again: the same version only refreshes whether it can be written
 * now; a new version replaces an unedited text, and under an edit becomes the person's choice.
 */
export function followDisk(now: OpenDoc, disk: ProjectFile): OpenDoc {
  if (disk.stamp === now.file.stamp) return disk.writable === now.file.writable ? now : { ...now, file: { ...now.file, writable: disk.writable } };
  return now.dirty ? { ...now, conflict: disk } : { ...now, file: disk, text: disk.text ?? "", deleted: false };
}
