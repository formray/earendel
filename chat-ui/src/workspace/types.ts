/**
 * Shapes of the host routes this area uses that the generated contract (`@/contract`) does not carry
 * yet: the job review, undo and redo (docs/0.6.0/panels-progress.md, gap G2). Each is the host's own
 * JSON as today's routes answer it; when session 2 adds them to `contract/chat/v1`, the generated
 * types replace these.
 */

/** One file of a job as the project review lists it (G2, `/earendel/projects/review`). */
export type ReviewFile = {
  path: string;
  op: string;
  plus?: number | null;
  minus?: number | null;
  diff?: string | null;
  /** The host cut the diff at its limit (64 KB). */
  diff_truncated?: boolean;
};

/** A job in the review's history (newest first), or the undo that can be redone. */
export type ReviewJob = { job_id: string; request?: string; files?: string[] };

export type Review = {
  project_id: string;
  job_id?: string | null;
  request?: string;
  files: ReviewFile[];
  changed_outside?: string[];
  open_intents?: unknown[];
  restorable?: boolean;
  /** The files changed outside Arc can stay and the others go back. */
  restorable_skipping?: boolean;
  history?: ReviewJob[];
  redo?: ReviewJob | null;
};

/** A refusal's body, as the projects routes answer a 409. */
export type Refusal = { reason?: string; paths?: string[] };

/** `review/restore`'s answer: one job (`restored`, `skipped`) or several (`undone`, `stopped`). */
export type RestoreResult = {
  project_id: string;
  job_id: string;
  restored?: { path: string }[];
  skipped?: string[];
  undone?: unknown[];
  stopped?: Refusal;
};

export type RedoResult = { project_id: string; job_id: string; redone?: string[] };
