import type { RedoResult, Refusal, RestoreResult, Review, ReviewFile, ReviewJob } from "../types";

/** The UI's translator (`useT()`), passed in so these texts stay pure and testable. */
export type T = (text: string, vars?: Record<string, string | number>) => string;

/** What the person reads before anything changes. */
export type UndoPlan =
  | { kind: "nothing"; text: string }
  | { kind: "blocked"; title: string; text: string }
  /** `skip`: the files changed outside Arc stay as they are and the others go back. */
  | { kind: "confirm"; title: string; text: string; skip: boolean }
  /** Nothing to undo, but the last undo can be redone. */
  | { kind: "redo"; title: string; text: string };

/** «a, b, c» for up to six paths, then «and one more» or «and N more». */
export function listed(t: T, paths: readonly string[]): string {
  const shown = paths.slice(0, 6).join(", ");
  if (paths.length === 7) return t("{list} and one more", { list: shown });
  return paths.length > 6 ? t("{list} and {n} more", { list: shown, n: paths.length - 6 }) : shown;
}

/** «“request” · N files», for lists of jobs. */
export function jobTitle(t: T, job: ReviewJob): string {
  const request = (job.request ?? "").trim();
  const text = request ? t("“{request}”", { request: request.length > 70 ? request.slice(0, 70) + "…" : request }) : t("Job without a request");
  const n = job.files?.length ?? 0;
  return n === 1 ? t("{job} · 1 file", { job: text }) : t("{job} · {n} files", { job: text, n });
}

export function undoPlan(t: T, review: Review): UndoPlan {
  const outside = review.changed_outside ?? [];
  if (!review.job_id || review.files.length === 0) {
    if (review.redo) {
      return {
        kind: "redo",
        title: t("Redo the last undone job?"),
        text: t("You undid {job}. Redo puts {files} back as Arc left them.", { job: jobTitle(t, review.redo), files: listed(t, review.redo.files ?? []) }),
      };
    }
    return { kind: "nothing", text: t("No job to undo in this project: Arc has not changed its files yet, or you have already put them back.") };
  }
  const blocked = t("This job cannot be undone from here");
  const raw = (review.request ?? "").trim();
  const request = raw.length > 160 ? raw.slice(0, 160) + "…" : raw;
  const named = request ? t("Job: “{request}”", { request }) + "\n\n" : "";
  const intents = review.open_intents ?? [];
  if (outside.length && !intents.length && review.restorable_skipping) {
    const back = review.files.length - outside.length;
    const paths = listed(t, outside);
    const kept = outside.length === 1
      ? t("You changed {paths} after Arc’s job. It will stay as it is.", { paths })
      : t("You changed {paths} after Arc’s job. These files will stay as they are.", { paths });
    const others = back === 1
      ? t("The other file will be restored to its state before the job. The changes are shown below.")
      : t("The other {n} files will be restored to their state before the job. The changes are shown below.", { n: back });
    return { kind: "confirm", title: t("Undo this job?"), text: `${named}${kept} ${others}`, skip: true };
  }
  if (outside.length) {
    return { kind: "blocked", title: blocked, text: t("After Arc’s job these files were changed outside Arc: {paths}. Undoing would erase those changes, so I am not touching anything.", { paths: listed(t, outside) }) };
  }
  if (intents.length) {
    return { kind: "blocked", title: blocked, text: t("The job stopped while it was writing a file and I do not know what state it left it in, so I am not touching anything.") };
  }
  if (!review.restorable) {
    return { kind: "blocked", title: blocked, text: t("The copy from before one of the files is missing: I cannot put it back with certainty, so I am not touching anything.") };
  }
  const n = review.files.length;
  const body = n === 1
    ? t("1 file will be restored to its state before the job. The changes are shown below. Other project files will stay as they are.")
    : t("{n} files will be restored to their state before the job. The changes are shown below. Other project files will stay as they are.", { n });
  return { kind: "confirm", title: t("Undo this job?"), text: named + body, skip: false };
}

/** Undoing an earlier job undoes every newer one first: the list, newest first, up to `jobId`. */
export function undoThroughText(t: T, history: readonly ReviewJob[], jobId: string): string {
  const end = history.findIndex((j) => j.job_id === jobId);
  if (end < 0) return "";
  const lines = history.slice(0, end + 1).map((j, i) => `${i + 1}. ${jobTitle(t, j)}`);
  return `${t("I am undoing these {n} jobs, from the most recent to the oldest:", { n: lines.length })}\n${lines.join("\n")}\n\n${t("If one cannot be undone I stop there: the ones already undone stay undone.")}`;
}

/** One file in the list: what Arc did and what undoing does. */
export function undoFileLine(t: T, file: ReviewFile, kept = false): string {
  // `kept`: «Undo the other files» leaves this file, changed outside Arc, as it is.
  if (kept) return t("{path} · changed after Arc’s job, stays as it is", { path: file.path });
  if (file.op === "added") return t("{path} · created by Arc, will be removed", { path: file.path });
  if (file.op === "deleted") return t("{path} · deleted by Arc, will be recreated", { path: file.path });
  const counts = file.plus != null && file.minus != null ? ` (+${file.plus} −${file.minus})` : "";
  return t("{path} · changed by Arc, goes back to how it was", { path: file.path }) + counts;
}

/** A refused or failed request in plain words; `status` 0 is no answer at all. */
export function undoRefusal(t: T, status: number, refusal: Refusal = {}): string {
  if (status === 0) return t("Local runtime not reachable. Try again when Earendel is available.");
  if (status === 401 || status === 403) return t("Access to the projects is not available. Reopen Earendel and try again.");
  // The route itself is missing: a host from before the review and undo routes.
  if (status === 404 && refusal.reason === "not_found") return t("This version of Earendel cannot undo a job yet.");
  // The route answers, but the host does not know the job (contract 1.21.0).
  if (status === 404 && refusal.reason === "job_not_found") return t("This job is no longer available in Earendel.");
  const paths = listed(t, refusal.paths ?? []);
  const pathOrFile = paths || t("a file");
  const untouched = " " + t("No file was touched.");
  switch (refusal.reason) {
    case "not_last_job": return t("Meanwhile the project was changed by another job: open Undo again to see the right one.") + untouched;
    case "changed_outside_arc": return t("After Arc’s job some files were changed outside Arc: {paths}.", { paths }) + untouched;
    case "job_interrupted_during_write": return t("The job stopped while it was writing {file}.", { file: pathOrFile }) + untouched;
    case "snapshot_missing": return t("The copy from before {file} is missing.", { file: pathOrFile }) + untouched;
    case "project_busy": return t("Arc is working on this project: wait for it to finish, then try again.");
    case "nothing_to_redo": return t("There is no undo to redo: open Undo again to see the state.") + untouched;
    case "newer_job": return t("After the undo Arc did another job: redoing would erase that job.") + untouched;
    case "workspace_refused":
    case "journal_unreadable": return t("The project did not accept the restore.") + untouched;
    default: return t("Undo failed (HTTP {status}). The runtime did not confirm the result.", { status });
  }
}

/** The restore's result for exactly these jobs (the host names the oldest undone), or null when the answer is about something else. */
export function undoDone(t: T, r: RestoreResult, oldestJobId: string, projectId: string): string | null {
  if (r.project_id !== projectId || r.job_id !== oldestJobId) return null;
  if (r.undone) {
    const n = r.undone.length;
    const text = n === 1 ? t("1 job undone.") : t("{n} jobs undone, from the most recent.", { n });
    return r.stopped ? text + " " + t("Then I stopped:") + " " + undoRefusal(t, 409, r.stopped) : text;
  }
  if (!r.restored) return null;
  const paths = r.restored.map((x) => x.path);
  let text = paths.length === 1
    ? t("Job undone: 1 file is back as it was ({files}).", { files: listed(t, paths) })
    : t("Job undone: {n} files are back as they were ({files}).", { n: paths.length, files: listed(t, paths) });
  if (r.skipped?.length) text += " " + t("Left as you changed them: {files}.", { files: listed(t, r.skipped) });
  return text;
}

/** The redo's result for exactly this job, or null. */
export function undoRedone(t: T, r: RedoResult, jobId: string, projectId: string): string | null {
  if (r.project_id !== projectId || r.job_id !== jobId || !r.redone) return null;
  const files = listed(t, r.redone);
  return r.redone.length === 1
    ? t("Job redone: 1 file is back as Arc left it ({files}).", { files })
    : t("Job redone: {n} files are back as Arc left them ({files}).", { n: r.redone.length, files });
}
