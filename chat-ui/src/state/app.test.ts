import { describe, expect, it } from "vitest";
import type { ChatEvent } from "@/contract";
import { applyAppEvent, emptyApp, isRunning, pendingFor, runningFrom, type AppData } from "./app";

const conv = (id: string, title = "t") => ({ id, title, created_at: 1, updated_at: 1, pinned: false, archived: false, seq: 0 });
const e = (seq: number, type: string, data: unknown, conversation_id?: string) => ({ seq, type, at: 1, data, conversation_id }) as ChatEvent;
const run = (d: AppData, evs: ChatEvent[]) => evs.reduce((acc, x) => {
  const r = applyAppEvent(acc, x);
  if ("reload" in r) throw new Error(r.reload);
  return r.data;
}, d);

describe("applyAppEvent", () => {
  it("keeps the list in step with created / updated / deleted", () => {
    const d = run(emptyApp(), [e(1, "conversation.created", conv("a")), e(2, "conversation.created", conv("b")), e(3, "conversation.updated", conv("a", "renamed")), e(4, "conversation.deleted", { id: "b" })]);
    expect(Object.values(d.conversations).map((c) => c.title)).toEqual(["renamed"]);
  });
  it("knows which conversations are working and which wait for the person", () => {
    const ap = { id: "p", conversation_id: "a", kind: "command", status: "pending", created_at: 1, expires_at: 2 };
    let d = run(emptyApp(), [e(1, "turn.started", { message_id: "m" }, "a"), e(2, "approval.requested", ap, "a")]);
    expect(isRunning(d, "a")).toBe(true);
    expect(pendingFor(d, "a")).toBe(1);
    d = run(d, [e(3, "approval.resolved", { ...ap, status: "answered" }, "a"), e(4, "turn.finished", { message_id: "m", status: "complete" }, "a")]);
    expect(isRunning(d, "a")).toBe(false);
    expect(pendingFor(d, "a")).toBe(0);
  });
  it("marks the jobs it knows undone and redone (1.56.0, C1)", () => {
    const job = { id: "j", conversation_id: "a", message_id: "m", project: "p", project_dir: "/p", status: "delivered", started_at: 1, steps: [], changes: [] };
    let d = run(emptyApp(), [e(1, "job.finished", job, "a"), e(2, "job.undone", { project_id: "chat/p", job_ids: ["j", "other"] }, "a")]);
    expect(d.jobs["j"]!.undone).toBe(true);
    expect(d.jobs["other"]).toBeUndefined();
    d = run(d, [e(3, "job.redone", { project_id: "chat/p", job_id: "j" }, "a")]);
    expect(d.jobs["j"]!.undone).toBeUndefined();
  });
  it("asks for a reload on a gap, and asks to refresh models/settings", () => {
    const d = run(emptyApp(), [e(1, "conversation.created", conv("a"))]);
    expect(applyAppEvent(d, e(3, "x", {}))).toEqual({ reload: "gap" });
    const r = applyAppEvent(d, e(2, "models.updated", {}));
    expect("data" in r && r.refresh).toBe("models");
  });
});

describe("runningFrom (GET /turns at boot)", () => {
  it("groups the answers under way by chat, oldest first, so a reloaded page shows them running", () => {
    const running = runningFrom([
      { conversation_id: "c1", message_id: "m2", status: "queued", created_at: 20 },
      { conversation_id: "c2", message_id: "m9", status: "running", created_at: 5 },
      { conversation_id: "c1", message_id: "m1", status: "running", created_at: 10 },
    ]);
    expect(running).toEqual({ c1: ["m1", "m2"], c2: ["m9"] });
    expect(isRunning({ ...emptyApp(), running }, "c1")).toBe(true);
    expect(isRunning({ ...emptyApp(), running }, "c3")).toBe(false);
  });
});
