import type { DocState } from "./useDocument";

type T = (text: string, vars?: Record<string, string | number>) => string;

const NO_ANSWER = "Earendel does not answer. Try again in a few seconds.";

/** Why the project's file list cannot be shown, in plain words (never the host's own message). */
export function listRefusal(t: T, httpStatus: number, code: string): string {
  if (httpStatus === 0) return t(NO_ANSWER);
  return t("The project files cannot be read ({code}).", { code });
}

/** Why a file cannot be shown, in plain words. */
export function openRefusal(t: T, httpStatus: number, code: string): string {
  if (httpStatus === 0) return t(NO_ANSWER);
  if (code === "not_found") return t("This file is no longer in the project.");
  if (code === "outside_project") return t("This file is outside the project or it is a link.");
  if (code === "restricted") return t("This file cannot be shown here.");
  return t("The file cannot be opened ({code}).", { code });
}

/** A refused save in plain words (CodeEditor.swift). */
export function saveRefusal(t: T, code: string): string {
  switch (code) {
    case "project_busy": return t("Arc is working on this project: the file can be saved when it has finished.");
    case "mixed_line_ends": return t("This file has mixed line ends: it is open read-only so they do not change.");
    case "not_text": return t("This file is no longer text on disk: it cannot be saved from the editor.");
    case "outside_project": return t("This file cannot be saved from here: it is outside the project or it is a link.");
    case "changed_on_disk": return t("The file changed on disk: choose which version to keep.");
    case "unreachable": return t("Saving failed: Earendel does not answer.");
    default: return t("Saving failed ({code}).", { code });
  }
}

/** Why the open file is read-only right now, or null: a job running, then the host's own `writable`. */
export function lockReason(t: T, doc: Extract<DocState, { status: "open" }>, arcWorking: boolean): string | null {
  if (arcWorking) return t("Arc is working on this project");
  if (doc.file.writable) return null;
  return doc.file.line_ends === "mixed" ? t("Mixed line ends: read only") : t("Read only");
}
