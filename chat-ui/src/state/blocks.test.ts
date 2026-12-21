import { describe, expect, it } from "vitest";
import type { Part } from "@/contract";
import { groupParts, liveActivity, toolLabel } from "./blocks";

const tool = (name: string, status: "running" | "ok" | "error" = "ok"): Part => ({ type: "tool_call", call_id: name, name, arguments: {}, status, started_at: 1 });

describe("groupParts", () => {
  it("folds consecutive tool calls into one group and keeps text, thinking and notices apart", () => {
    const parts: Part[] = [
      { type: "thinking", text: "hm", duration_ms: 10 },
      tool("query_table"), tool("query_table"),
      { type: "text", text: "Answer" },
      { type: "notice", level: "info", text: "n" },
    ];
    expect(groupParts(parts).map((b) => b.kind)).toEqual(["thinking", "tools", "text", "notice"]);
    const g = groupParts(parts)[1];
    expect(g?.kind === "tools" && g.parts.length).toBe(2);
  });

  it("gives a job the approvals and files that come after it", () => {
    const parts: Part[] = [
      { type: "thinking", text: "x" },
      { type: "job", job_id: "j" },
      { type: "approval", approval_id: "a1" },
      { type: "approval", approval_id: "a2" },
      { type: "file", attachment_id: "zip" },
    ];
    const blocks = groupParts(parts);
    expect(blocks.map((b) => b.kind)).toEqual(["thinking", "job"]);
    const j = blocks[1];
    expect(j?.kind === "job" && j.approvals).toEqual(["a1", "a2"]);
    expect(j?.kind === "job" && j.files).toEqual(["zip"]);
  });

  it("keeps approvals and files of a turn without a job as their own blocks", () => {
    expect(groupParts([{ type: "approval", approval_id: "a" }, { type: "file", attachment_id: "f" }]).map((b) => b.kind)).toEqual(["approval", "file"]);
  });
});

describe("liveActivity", () => {
  const base = { status: "running" as const, created_at: 1000, parts: [] as Part[] };
  it("says Thinking from the first second, timed from the turn's start", () => {
    expect(liveActivity(base, {}, {})).toEqual({ label: "Thinking", since: 1000 });
  });
  it("times a turn from when it started, when known (a queued answer waited before)", () => {
    expect(liveActivity(base, {}, {}, 7000).since).toBe(7000);
  });
  it("names the running tool", () => {
    expect(liveActivity({ ...base, parts: [tool("query_table", "running")] }, {}, {}).label).toBe("Reading the table");
  });
  it("says Writing while text grows", () => {
    expect(liveActivity({ ...base, parts: [{ type: "text", text: "a" }] }, {}, {}).label).toBe("Writing");
  });
  it("a pending card wins over everything: the person is needed", () => {
    const parts: Part[] = [{ type: "job", job_id: "j" }, { type: "approval", approval_id: "a" }];
    const r = liveActivity({ ...base, parts }, { j: { status: "running", progress: { phase: "generation" } } }, { a: { status: "pending" } });
    expect(r.label).toBe("Waiting for your answer");
  });
  it("follows the job's phase while it runs", () => {
    const r = liveActivity({ ...base, parts: [{ type: "job", job_id: "j" }] }, { j: { status: "running", progress: { phase: "check", round: 2, round_limit: 8 } } }, {});
    expect(r).toEqual({ label: "Running checks", since: 1000, round: 2, limit: 8 });
  });
  it("uses the current reasoning step until the actor names a file", () => {
    const parts: Part[] = [{ type: "job", job_id: "j" }];
    const steps = [{ seq: 1, at: 1001, kind: "thinking" as const, title: "Plan", status: "running" as const }];
    const show = (phase: string) => liveActivity({ ...base, parts }, { j: { status: "running", progress: { phase }, steps } }, {}).label;
    expect(show("first_action")).toBe("Thinking");
    expect(show("generation")).toBe("Thinking");
    expect(show("preparing_file")).toBe("Preparing a file");
    expect(show("check")).toBe("Running checks");
  });
  it("reports a proposed file or edit without restarting the timer or claiming a write", () => {
    expect(liveActivity({ ...base, parts: [] }, {}, {}, 750, true)).toEqual({ label: "Preparing a file", since: 750 });
    expect(liveActivity({ ...base, parts: [] }, {}, {}, 750, false)).toEqual({ label: "Thinking", since: 750 });
    for (const [phase, label] of [["preparing_file", "Preparing a file"], ["preparing_edit", "Preparing an edit"]] as const) {
      const progress = { phase, round: 3, round_limit: 80 };
      const activity = liveActivity({ ...base, parts: [{ type: "job", job_id: "j" }] }, { j: { status: "running", progress } }, {}, 750);
      expect(activity).toEqual({ label, since: 750, round: 3, limit: 80 });
    }
  });
  it("a queued answer waits for the turn before it", () => {
    expect(liveActivity({ ...base, status: "queued" }, {}, {}).label).toBe("Waiting for the previous answer");
  });
});

describe("the host's «#» search step (1.48.0)", () => {
  it("names it in words, as the other steps", () => {
    expect(toolLabel("search_knowledge")).toBe("Searching the knowledge");
  });
});
