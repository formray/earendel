import { api } from "@/state/store";
import { windowId } from "@/state/windowId";
import type { RedoResult, RestoreResult, Review } from "../types";
import type { UndoSource } from "../undo/source";
import type { RecipeStep } from "./model";

/**
 * The host's `/earendel/projects*` and `/earendel/cloud/projects` (not in the v1 contract; read with
 * the parsers in `model.ts`). They take the chat's session and this window's id, as the Swift window
 * sent its own: the host refuses a call without it (`native_selection_required`).
 */
const call = <T = unknown>(method: "GET" | "POST", path: string, body?: object) => api().host().request<T>(method, path, body, { "X-Earendel-Window": windowId() });

export const projects = {
  list: () => call("GET", "/projects"),
  /** A working copy of the folder the person chose in the shell's own panel. */
  importFolder: (path: string) => call("POST", "/projects/import", { path }),
  recipe: (project_id: string) => call("POST", "/projects/recipe", { project_id }),
  /** An empty line removes that step. */
  editRecipe: (project_id: string, commands: Record<RecipeStep, string>) => call("POST", "/projects/recipe/edit", { project_id, commands }),
  inspectData: (project_id: string) => call("POST", "/projects/data/inspect", { project_id }),
  /** Copies a closed SQLite file the person chose; `closed_confirmed` is their answer to «Is the database closed in every app?». */
  importData: (project_id: string, path: string) => call("POST", "/projects/data/import", { project_id, path, closed_confirmed: true }),
  rollbackData: (project_id: string) => call("POST", "/projects/data/rollback", { project_id }),
  cloud: () => call("GET", "/cloud/projects"),
  setCloud: (project: string, allow: boolean) => call("POST", "/cloud/projects", { project, allow }),
};

/**
 * «Undo this job…» on a project: its last job, or earlier ones. The host's restore names the oldest
 * job to undo (`job_id`) and the newest the review showed (`last_job_id`).
 */
export const projectUndo = (project_id: string): UndoSource => ({
  review: () => call<Review>("POST", "/projects/review", { project_id }),
  undo: (job, o) =>
    call<RestoreResult>("POST", "/projects/review/restore", {
      project_id,
      job_id: o.through_job_id ?? job,
      ...(o.through_job_id && { last_job_id: job }),
      ...(o.skip_changed && { skip_changed: true }),
    }),
  redo: (job) => call<RedoResult>("POST", "/projects/review/redo", { project_id, job_id: job }),
});
