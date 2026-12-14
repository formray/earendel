import type { JobStep } from "@/contract";

export interface StepRow {
  step: JobStep;
  count: number;
}

/** Consecutive steps with the same title and nothing of their own to show become one line with a
 *  count (a job's "fix and check" rounds), keeping the latest so its status shows. A step with a
 *  detail or an exit code is evidence and stays on its own, and so does a failed one. */
export function foldRepeats(steps: JobStep[]): StepRow[] {
  const rows: StepRow[] = [];
  const plain = (s: JobStep) => !s.detail && s.exit_code == null && s.status !== "error";
  for (const s of steps) {
    const last = rows[rows.length - 1];
    if (last && plain(s) && plain(last.step) && last.step.title === s.title) {
      last.step = s;
      last.count++;
    } else rows.push({ step: s, count: 1 });
  }
  return rows;
}
