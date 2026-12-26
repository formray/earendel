import { ApiError } from "@/api/client";
import type { RedoResult, Refusal, RestoreResult, Review } from "../types";

export type UndoOptions = { skip_changed?: boolean; through_job_id?: string };

/**
 * Where «Undo this job…» reads the review and acts: a chat's job (the v1 plan, G2) or a project of
 * the Projects page (the host's `/earendel/projects/review*`). Make one per dialog, not per render.
 */
export type UndoSource = {
  /** A card or visible diff targets a particular job. A project menu reviews the folder's latest changes. */
  selectedJob?: string;
  folder?: string;
  review(): Promise<Review>;
  /** Undoes `job` (the newest the review showed), or every job back to `through_job_id`. */
  undo(job: string, o: UndoOptions): Promise<RestoreResult>;
  redo(job: string): Promise<RedoResult>;
};

/** A refusal's status and reason: the v1 error code, or the projects routes' `{reason, paths}` body. */
export function refusalOf(e: unknown): { status: number } & Refusal {
  if (!(e instanceof ApiError)) return { status: 0 };
  const body = e.body as { reason?: unknown; paths?: unknown } | undefined;
  const reason = typeof body?.reason === "string" ? body.reason : e.code;
  const paths = Array.isArray(body?.paths) ? body.paths.filter((p): p is string => typeof p === "string") : undefined;
  return { status: e.status, reason, ...(paths && { paths }) };
}
