import { describe, expect, it } from "vitest";
import { job } from "./fixtures";
import type { AgentsState } from "../agents/api";
import { byProject, changeLine, duration, filterJobs, helpersOf, projectsOf, stateOf } from "./model";

describe("stateOf", () => {
  it("maps the host's status to the page's five states", () => {
    expect(stateOf(job({ status: "running" }))).toBe("running");
    expect(stateOf(job({ status: "stopping" }))).toBe("running");
    expect(stateOf(job({ status: "delivered" }))).toBe("done");
    expect(stateOf(job({ status: "stopped" }))).toBe("stopped");
    expect(stateOf(job({ status: "failed" }))).toBe("failed");
  });
  it("an undone job is «Undone», however it ended (1.56.0, C1)", () => {
    expect(stateOf(job({ status: "delivered", undone: true }))).toBe("undone");
    expect(stateOf(job({ status: "failed", undone: true }))).toBe("undone");
    expect(filterJobs([job({ id: "u", undone: true }), job({ id: "d" })], { state: "undone" }).map((j) => j.id)).toEqual(["u"]);
  });
});

describe("filterJobs", () => {
  const jobs = [job({ id: "a", project: "one", status: "running" }), job({ id: "b", project: "two" }), job({ id: "c", project: "one", status: "failed" })];
  it("keeps every job without filters", () => expect(filterJobs(jobs, {}).map((j) => j.id)).toEqual(["a", "b", "c"]));
  it("keeps one project's jobs", () => expect(filterJobs(jobs, { project: "one" }).map((j) => j.id)).toEqual(["a", "c"]));
  it("keeps one state's jobs", () => expect(filterJobs(jobs, { state: "failed" }).map((j) => j.id)).toEqual(["c"]));
  it("combines both", () => expect(filterJobs(jobs, { project: "one", state: "done" })).toEqual([]));
});

describe("byProject", () => {
  it("groups jobs by project, the project worked on last first, newest job first in each", () => {
    const groups = byProject([job({ id: "a", project: "one", started_at: 1 }), job({ id: "b", project: "two", started_at: 3 }), job({ id: "c", project: "one", started_at: 2 })]);
    expect(groups.map((g) => [g.project, g.jobs.map((j) => j.id)])).toEqual([
      ["two", ["b"]],
      ["one", ["c", "a"]],
    ]);
  });
  it("lists each project once, in the same order, for the filter", () => {
    expect(projectsOf([job({ project: "one", started_at: 1 }), job({ project: "two", started_at: 3 }), job({ project: "one", started_at: 2 })])).toEqual(["two", "one"]);
  });
});

describe("duration", () => {
  it("is how long a finished job took", () => expect(duration(job(), 0)).toBe("1 min 12 s"));
  it("is how long a running job has been going", () => expect(duration(job({ status: "running", finished_at: null }), Date.UTC(2026, 11, 4, 9, 0, 8))).toBe("8 s"));
  it("is empty when a finished job has no end", () => expect(duration(job({ finished_at: null }), 0)).toBe(""));
});

describe("changeLine", () => {
  it("counts the files written, changed and removed", () => {
    const changes = [
      { path: "a", change: "added" as const, diff_truncated: false },
      { path: "b", change: "added" as const, diff_truncated: false },
      { path: "c", change: "modified" as const, diff_truncated: false },
      { path: "d", change: "deleted" as const, diff_truncated: false },
    ];
    expect(changeLine("en", changes)).toBe("Wrote 2 files · Edited 1 file · Removed 1 file");
    expect(changeLine("it", changes)).toBe("Ha scritto 2 file · Ha modificato 1 file · Ha tolto 1 file");
  });
  it("is empty without changes", () => expect(changeLine("en", [])).toBe(""));
});

describe("helpersOf", () => {
  const tree = (chat: string, ids: string[]): AgentsState => ({ jobs: [{ id: "t1", status: "working", chat_id: chat, agents: ids.map((id) => ({ id, status: "working" })) }] });
  it("hangs the helpers of a chat's agent tree under that chat's newest job only", () => {
    const older = job({ id: "a", started_at: 1 });
    const newer = job({ id: "b", started_at: 2 });
    const state = tree("chat-1", ["h1", "h2"]);
    expect(helpersOf(newer, [older, newer], state).map((h) => h.id)).toEqual(["h1", "h2"]);
    expect(helpersOf(older, [older, newer], state)).toEqual([]);
  });
  it("has none without agent state", () => expect(helpersOf(job(), [job()], null)).toEqual([]));
});
