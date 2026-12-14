import type { Job } from "@/contract";
import type { Review } from "../types";
import { diffLines } from "./diff";

/** One file in Changes: what Arc's last job did to it, with its diff when the host gave one. */
export type ChangeRow = { path: string; op: "added" | "modified" | "deleted"; plus: number; minus: number; diff: string | null; truncated: boolean };

const OPS: Record<string, ChangeRow["op"]> = { added: "added", created: "added", new: "added", deleted: "deleted", removed: "deleted" };

function counted(diff: string | null | undefined) {
  let plus = 0;
  let minus = 0;
  for (const l of diffLines(diff ?? "")) {
    if (l.kind === "added") plus++;
    else if (l.kind === "removed") minus++;
  }
  return { plus, minus };
}

/** The review's files (G2: 64 KB diffs, the host's own counts). */
export const reviewRows = (review: Review): ChangeRow[] =>
  review.files.map((f) => {
    const c = f.plus == null || f.minus == null ? counted(f.diff) : { plus: f.plus, minus: f.minus };
    return { path: f.path, op: OPS[f.op] ?? "modified", ...c, diff: f.diff ?? null, truncated: !!f.diff_truncated };
  });

/** A job's own changes, as its events carried them (shorter diffs), until the review route answers. */
export const jobRows = (job: Job): ChangeRow[] =>
  job.changes.map((c) => ({ path: c.path, op: c.change, ...counted(c.diff), diff: c.diff ?? null, truncated: c.diff_truncated }));

/** «+N −M» over every file. */
export const totals = (rows: ChangeRow[]) => rows.reduce((a, r) => ({ plus: a.plus + r.plus, minus: a.minus + r.minus }), { plus: 0, minus: 0 });

/** The file's name and the folder it is in, for a row that shows the name first and the folder dimmer. */
export function nameAndFolder(path: string) {
  const i = path.lastIndexOf("/");
  return i < 0 ? { name: path, folder: "" } : { name: path.slice(i + 1), folder: path.slice(0, i) };
}
