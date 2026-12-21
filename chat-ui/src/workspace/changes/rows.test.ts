import { describe, expect, it } from "vitest";
import type { Job } from "@/contract";
import { jobRows, nameAndFolder, reviewRows, totals } from "./rows";

const diff = "--- a/m.py\n+++ b/m.py\n@@ -1,2 +1,3 @@\n a\n-b\n+c\n+d\n";

describe("change rows", () => {
  it("uses whole-file counts when the snapshot omits or shortens the diff", () => {
    const job = { changes: [
      { path: "telemetry.py", change: "modified", plus: 21, minus: 1, diff_truncated: false },
      { path: "test.py", change: "added", plus: 73, minus: 0, diff: "+partial", diff_truncated: true },
    ] } as Job;
    expect(totals(jobRows(job))).toEqual({ plus: 94, minus: 1 });
  });

  it("count a job's lines from its diff", () => {
    const job = { changes: [{ path: "src/m.py", change: "modified", diff, diff_truncated: false }, { path: "new.md", change: "added", diff: null, diff_truncated: false }] } as unknown as Job;
    const rows = jobRows(job);
    expect(rows.map((r) => [r.path, r.op, r.plus, r.minus])).toEqual([["src/m.py", "modified", 2, 1], ["new.md", "added", 0, 0]]);
    expect(totals(rows)).toEqual({ plus: 2, minus: 1 });
  });

  it("keep the review's own counts and name its operations", () => {
    const rows = reviewRows({ project_id: "p", files: [{ path: "a", op: "created", plus: 9, minus: 0, diff }, { path: "b", op: "deleted", diff, diff_truncated: true }] });
    expect(rows.map((r) => [r.op, r.plus, r.minus, r.truncated])).toEqual([["added", 9, 0, false], ["deleted", 2, 1, true]]);
  });

  it("split a path into name and folder", () => {
    expect(nameAndFolder("src/game/main.py")).toEqual({ name: "main.py", folder: "src/game" });
    expect(nameAndFolder("README.md")).toEqual({ name: "README.md", folder: "" });
  });
});
