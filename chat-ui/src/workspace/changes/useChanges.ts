import { useEffect, useState } from "react";
import type { Job } from "@/contract";
import { ApiError } from "@/api/client";
import { useT } from "@/i18n/i18n";
import { useStore } from "@/state/store";
import { review as reviewApi } from "../api";
import { useWorkspace } from "../store";
import { latestProjectJob } from "../jobs";
import type { Refusal, Review } from "../types";
import { undoRefusal } from "../undo/plan";
import { refusalOf } from "../undo/source";
import { jobRows, reviewRows, type ChangeRow } from "./rows";

export type Changes =
  | { kind: "message"; text: string }
  /** `review` is null while the host has no review route (G2): the rows are the job's own changes then. */
  | { kind: "rows"; job: Job; request: string; rows: ChangeRow[]; review: Review | null };

/**
 * What Arc's last job in the shown chat changed, before that job → now: the host's review when it
 * answers, else the job's own changes. Read again whenever the job's state or files change, and after an undo or redo.
 */
export function useChanges(request: (job: Job) => string): Changes {
  const t = useT();
  const conv = useStore((s) => s.conv);
  const job = latestProjectJob(conv);
  const [answer, setAnswer] = useState<{ key: string; review: Review | null; refused?: { status: number } & Refusal } | null>(null);
  const jobId = job?.id;
  const restores = useWorkspace((s) => s.restores);
  const key = job ? `${job.id}:${job.status}:${job.changes.length}:${restores}` : "";

  useEffect(() => {
    if (!jobId) return;
    let live = true;
    reviewApi.get(jobId).then(
      (review) => live && setAnswer({ key, review }),
      (e: unknown) => {
        if (!live) return;
        // Only a host without the review route (404 not_found, 405) falls back to the job's own changes; an unknown job is `job_not_found`.
        const missing = e instanceof ApiError && (e.status === 405 || (e.status === 404 && e.code === "not_found"));
        setAnswer({ key, review: null, refused: missing ? undefined : refusalOf(e) });
      },
    );
    return () => {
      live = false;
    };
  }, [key, jobId]);

  if (!conv?.conversation.project && !job) return { kind: "message", text: t("No project") };
  if (!job) return { kind: "message", text: t("No changes") };
  if (!answer || answer.key !== key) return { kind: "message", text: t("Loading…") };
  if (answer.refused) return { kind: "message", text: undoRefusal(t, answer.refused.status, answer.refused) };
  const rows = answer.review ? reviewRows(answer.review) : jobRows(job);
  const title = answer.review && answer.review.job_id !== job.id ? answer.review.request ?? "" : answer.review?.request || request(job);
  return { kind: "rows", job, request: title, rows, review: answer.review };
}
