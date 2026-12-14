import { beforeEach, describe, expect, it, vi } from "vitest";
import type { ChatApi } from "@/api/client";
import { useStore } from "@/state/store";
import { windowId } from "@/state/windowId";
import { projectUndo, projects } from "./api";

let request: ReturnType<typeof vi.fn>;
beforeEach(() => {
  request = vi.fn(() => Promise.resolve({}));
  useStore.setState({ api: { host: () => ({ request }) } as unknown as ChatApi });
});

describe("projects api (the host's /earendel/projects*)", () => {
  it("names this window on every call: the host ties the project's preview and copies to it", async () => {
    await projects.list();
    await projects.importFolder("/Users/me/site");
    expect(request).toHaveBeenNthCalledWith(1, "GET", "/projects", undefined, { "X-Earendel-Window": windowId() });
    expect(request).toHaveBeenNthCalledWith(2, "POST", "/projects/import", { path: "/Users/me/site" }, { "X-Earendel-Window": windowId() });
  });

  it("asks and sets a project's cloud consent", async () => {
    await projects.setCloud("p1", true);
    expect(request).toHaveBeenCalledWith("POST", "/cloud/projects", { project: "p1", allow: true }, expect.anything());
  });
});

describe("projectUndo (UndoJob.swift on a project)", () => {
  it("reads the project's review and undoes its last job", async () => {
    const source = projectUndo("p1");
    await source.review();
    await source.undo("j3", {});
    await source.undo("j3", { skip_changed: true });
    await source.redo("j3");
    const bodies = request.mock.calls.map((c) => [c[1], c[2]]);
    expect(bodies).toEqual([
      ["/projects/review", { project_id: "p1" }],
      ["/projects/review/restore", { project_id: "p1", job_id: "j3" }],
      ["/projects/review/restore", { project_id: "p1", job_id: "j3", skip_changed: true }],
      ["/projects/review/redo", { project_id: "p1", job_id: "j3" }],
    ]);
  });

  it("undoes earlier jobs as the host asks: the oldest picked, and the newest the review showed", async () => {
    await projectUndo("p1").undo("j3", { through_job_id: "j1" });
    expect(request).toHaveBeenCalledWith("POST", "/projects/review/restore", { project_id: "p1", job_id: "j1", last_job_id: "j3" }, expect.anything());
  });
});
