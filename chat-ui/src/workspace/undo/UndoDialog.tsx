import { useEffect, useState, type ReactNode } from "react";
import { useT } from "@/i18n/i18n";
import { laneHome, laneSlug } from "@/state/lanes";
import { projectIdOfDir } from "@/state/projects";
import { Button, cx, Dialog, Spinner } from "@/kit";
import { DiffView } from "../changes/DiffView";
import { restored } from "../store";
import { reviewRows } from "../changes/rows";
import type { Refusal, Review } from "../types";
import { refusalOf, type UndoOptions, type UndoSource } from "./source";
import { jobTitle, undoDone, undoFileLine, undoPlan, undoRedone, undoRefusal, undoThroughText } from "./plan";

type Step =
  | { kind: "loading" }
  | { kind: "review"; review: Review }
  | { kind: "earlier"; review: Review; through: string }
  | { kind: "working" }
  /** `redo`: the job just undone, which «Redo» puts back; `refused`: the host's refusal, put in words when shown. */
  | { kind: "result"; text?: string; refused?: { status: number } & Refusal; redo?: { job: string; project: string }; heading?: string };

// The journal identifies an imported project's worktree without the owner's directory.
function matchesFolder(folder: string, project: string) {
  const id = projectIdOfDir(folder);
  const home = laneHome(id);
  return id === project || (!!home && !!id && project === `${home}/.worktrees/${laneSlug(id)}`);
}

/**
 * «Undo this job…» (UndoJob.swift): the review first, with every file and its diff; then undo, or
 * undo the files Arc alone changed, or earlier jobs up to one picked; the result in words with Redo.
 * The host decides what can be undone; this only shows its answer. One kit dialog (tall: the file
 * list scrolls), its title, text, content and buttons following the step. `source` says where the
 * review comes from: a chat's job or a project of the Projects page.
 */
export function UndoDialog({ source, onClose }: { source: UndoSource; onClose: () => void }) {
  const t = useT();
  const [step, setStep] = useState<Step>({ kind: "loading" });

  useEffect(() => {
    let live = true;
    source.review().then(
      (review) => live && setStep({ kind: "review", review }),
      (e: unknown) => live && setStep({ kind: "result", refused: refusalOf(e) }),
    );
    return () => {
      live = false;
    };
  }, [source]);

  const run = async (review: Review, o: UndoOptions) => {
    const job = review.job_id;
    if (!job) return;
    setStep({ kind: "working" });
    try {
      const r = await source.undo(job, o);
      restored();
      // The host names the oldest job undone: the one picked, else this one.
      const done = undoDone(t, r, o.through_job_id ?? job, review.project_id);
      const text = done ?? t("Undo failed (HTTP {status}). The runtime did not confirm the result.", { status: 200 });
      // The box says what happened (C1): one job undone, or several back to the one picked.
      const heading = done ? ((r.undone?.length ?? 1) > 1 ? t("Jobs undone") : t("Job undone")) : undefined;
      setStep({ kind: "result", text, redo: done && !o.through_job_id ? { job, project: review.project_id } : undefined, heading });
    } catch (e) {
      setStep({ kind: "result", refused: refusalOf(e) });
    }
  };

  const redo = async (job: string, projectId: string) => {
    setStep({ kind: "working" });
    try {
      const r = await source.redo(job);
      restored();
      const done = undoRedone(t, r, job, projectId);
      setStep({ kind: "result", text: done ?? t("There is no undo to redo: open Undo again to see the state."), heading: done ? t("Job redone") : undefined });
    } catch (e) {
      setStep({ kind: "result", refused: refusalOf(e) });
    }
  };

  const shown = ((): { title: string; text?: ReactNode; body?: ReactNode; footer?: ReactNode } => {
    if (step.kind === "loading" || step.kind === "working") {
      return {
        title: t("Undo this job"),
        body: (
          <div className="flex items-center gap-2 text-ui text-muted">
            <Spinner />
            {step.kind === "loading" ? t("Reading what the job changed…") : t("Putting the files back…")}
          </div>
        ),
      };
    }
    if (step.kind === "result") {
      return {
        title: step.heading ?? t("Undo this job"),
        text: <span className="whitespace-pre-line text-ink">{step.text ?? undoRefusal(t, step.refused?.status ?? 0, step.refused)}</span>,
        footer: (
          <>
            {step.redo && (
              <Button variant="quiet" onClick={() => void redo(step.redo!.job, step.redo!.project)}>
                {t("Redo")}
              </Button>
            )}
            <Button variant="primary" onClick={onClose}>
              {t("Done")}
            </Button>
          </>
        ),
      };
    }
    if (step.kind === "earlier") {
      const history = step.review.history ?? [];
      return {
        title: t("Undo earlier jobs"),
        text: t("Pick the oldest job to undo: every newer job is undone first."),
        body: (
          <>
            <div role="radiogroup" aria-label={t("Jobs")} className="rounded-card border border-line">
              {history.map((j) => (
                <label key={j.job_id} className="flex cursor-pointer items-center gap-2 border-b border-edge px-3 py-1.5 text-small last:border-b-0 hover:bg-panel">
                  <input type="radio" name="through" checked={step.through === j.job_id} onChange={() => setStep({ ...step, through: j.job_id })} />
                  <span className="truncate">{jobTitle(t, j)}</span>
                </label>
              ))}
            </div>
            <p className="pt-3 text-small whitespace-pre-line">{undoThroughText(t, history, step.through)}</p>
          </>
        ),
        footer: (
          <>
            <Button variant="quiet" className="mr-auto" onClick={() => setStep({ kind: "review", review: step.review })}>
              {t("Back")}
            </Button>
            <Button variant="danger" disabled={!step.through} onClick={() => void run(step.review, { through_job_id: step.through })}>
              {t("Undo these jobs")}
            </Button>
          </>
        ),
      };
    }
    const review = step.review;
    const selected = source.selectedJob;
    if (source.folder && !matchesFolder(source.folder, review.project_id)) {
      return {
        title: t("This job cannot be undone from here"),
        text: t("The review belongs to another project. No files have been changed."),
        footer: <Button onClick={onClose}>{t("Close")}</Button>,
      };
    }
    // Review is folder-wide. Never substitute its latest job for a card the person picked.
    const selectedRedo = selected && selected === review.redo?.job_id;
    if (selected && selected !== review.job_id && !selectedRedo) {
      const history = review.history ?? [];
      const index = history.findIndex((j) => j.job_id === selected);
      if (index < 1 || history[0]?.job_id !== review.job_id) {
        return {
          title: t("This job cannot be undone from here"),
          text: t("This job is outside the available history. No files have been changed."),
          footer: <Button onClick={onClose}>{t("Close")}</Button>,
        };
      }
      return {
        title: t("Newer jobs changed this project"),
        text: t("Undoing the selected job also undoes every newer job in this folder. Review the list before confirming."),
        body: (
          <div className="space-y-2 text-small [overflow-wrap:anywhere]">
            <p>{t("Selected job · {job}", { job: jobTitle(t, history[index]!) })}</p>
            <p>{t("Latest job · {job}", { job: jobTitle(t, history[0]!) })}</p>
          </div>
        ),
        footer: <>
          <Button variant="quiet" onClick={onClose}>{t("Cancel")}</Button>
          <Button variant="primary" onClick={() => setStep({ kind: "earlier", review, through: selected })}>
            {t("Review {n} jobs…", { n: index + 1 })}
          </Button>
        </>,
      };
    }
    const plan = undoPlan(t, selectedRedo ? { ...review, job_id: null } : review);
    const earlier = (review.history?.length ?? 0) > 1;
    return {
      title: plan.kind === "nothing" ? t("Undo this job") : plan.title,
      text: <span className="whitespace-pre-line">{plan.text}</span>,
      body: plan.kind !== "nothing" && plan.kind !== "redo" && review.files.length > 0 ? <ReviewFiles review={review} skip={plan.kind === "confirm" && plan.skip} /> : undefined,
      footer: (
        <>
          {earlier && plan.kind !== "redo" && (
            <Button variant="quiet" className="mr-auto" onClick={() => setStep({ kind: "earlier", review, through: review.history?.[1]?.job_id ?? review.history?.[0]?.job_id ?? "" })}>
              {t("Earlier jobs…")}
            </Button>
          )}
          <Button variant="quiet" onClick={onClose}>
            {plan.kind === "confirm" || plan.kind === "redo" ? t("Cancel") : t("Close")}
          </Button>
          {plan.kind === "confirm" && (
            <Button variant="danger" onClick={() => void run(review, plan.skip ? { skip_changed: true } : {})}>
              {plan.skip ? t("Undo the other files") : t("Undo this job")}
            </Button>
          )}
          {plan.kind === "redo" && (
            <Button variant="primary" onClick={() => review.redo && void redo(review.redo.job_id, review.project_id)}>
              {t("Redo")}
            </Button>
          )}
        </>
      ),
    };
  })();

  const review = step.kind === "review" || step.kind === "earlier" ? step.review : null;
  const folder = source.folder ?? review?.project_id;
  const jobId = step.kind === "earlier" ? step.through : source.selectedJob ?? review?.job_id ?? review?.redo?.job_id;
  return (
    <Dialog tall width={640} title={shown.title} description={shown.text} footer={shown.footer} onClose={onClose}>
      {review && folder && (
        <div className="mb-3 rounded-control bg-panel px-3 py-2 text-caption text-muted [overflow-wrap:anywhere]">
          <div>{t("Project folder")}</div>
          <code className="text-ink">{folder}</code>
          {jobId && <div>{t("Job ID · {id}", { id: jobId })}</div>}
        </div>
      )}
      {shown.body}
    </Dialog>
  );
}

/** The job's files, each opening to its diff; a file changed outside Arc is marked (and, with `skip`, said to stay). */
function ReviewFiles({ review, skip }: { review: Review; skip: boolean }) {
  const t = useT();
  const [open, setOpen] = useState<string[]>([]);
  return (
    <ul className="rounded-card border border-line">
      {reviewRows(review).map((row, i) => {
        const shown = open.includes(row.path);
        const outside = (review.changed_outside ?? []).includes(row.path);
        return (
          <li key={row.path} className="border-b border-line last:border-b-0">
            <button
              type="button"
              aria-expanded={shown}
              onClick={() => setOpen(shown ? open.filter((p) => p !== row.path) : [...open, row.path])}
              className={cx("w-full px-3 py-1.5 text-left font-mono text-small hover:bg-panel", outside && "text-warn")}
            >
              {undoFileLine(t, review.files[i]!, skip && outside)}
            </button>
            {shown && <DiffView row={row} />}
          </li>
        );
      })}
    </ul>
  );
}
