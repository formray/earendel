import { describe, expect, it } from "vitest";
import type { JobStep } from "@/contract";
import { foldRepeats } from "./steps";

const step = (seq: number, title: string, extra: Partial<JobStep> = {}): JobStep =>
  ({ seq, kind: "note", title, status: "ok", ...extra }) as JobStep;

describe("foldRepeats", () => {
  it("folds consecutive steps with the same title into one line with a count", () => {
    const rows = foldRepeats([step(1, "brief"), step(2, "fix and check"), step(3, "fix and check"), step(4, "fix and check"), step(5, "build")]);
    expect(rows.map((r) => [r.step.title, r.count])).toEqual([
      ["brief", 1],
      ["fix and check", 3],
      ["build", 1],
    ]);
  });

  it("keeps the latest step of a run, so its status shows", () => {
    const rows = foldRepeats([step(1, "fix", { status: "ok" }), step(2, "fix", { status: "running" })]);
    expect(rows).toHaveLength(1);
    expect(rows[0]!.step.seq).toBe(2);
    expect(rows[0]!.step.status).toBe("running");
  });

  it("never folds steps that carry a detail or an exit code: each one is evidence", () => {
    const rows = foldRepeats([step(1, "npm test", { detail: "1 failed" }), step(2, "npm test", { detail: "ok" }), step(3, "ls", { exit_code: 0 }), step(4, "ls", { exit_code: 0 })]);
    expect(rows).toHaveLength(4);
  });

  it("does not fold a failed step into a run of good ones", () => {
    const rows = foldRepeats([step(1, "check"), step(2, "check", { status: "error" }), step(3, "check")]);
    expect(rows.map((r) => r.count)).toEqual([1, 1, 1]);
  });
});
