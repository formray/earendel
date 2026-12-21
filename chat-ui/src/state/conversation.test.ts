import { readFileSync } from "node:fs";
import { join } from "node:path";
import { describe, expect, it } from "vitest";
import type { ChatEvent, Message, Snapshot } from "@/contract";
import { applyEvent, applyEvents, fromSnapshot, type ConvState } from "./conversation";

const CONV = "c1";
const base: Snapshot = {
  conversation: { id: CONV, title: "T", created_at: 1, updated_at: 1, pinned: false, archived: false, personal_memory: true, params: {}, variables: {}, seq: 2 },
  messages: [],
  jobs: [],
  approvals: [],
  seq: 2,
};
const msg = (id: string, role: "user" | "assistant", over: Partial<Message> = {}): Message => ({
  id, conversation_id: CONV, role, status: role === "user" ? "complete" : "running",
  created_at: 1, updated_at: 1, parts: [], attachments: [], ...over,
});
let seq = 2;
const ev = (type: string, data: unknown, s?: number): ChatEvent =>
  ({ seq: s ?? ++seq, type, conversation_id: CONV, at: 5, data }) as ChatEvent;

function run(state: ConvState, events: ChatEvent[]): ConvState {
  for (const e of events) {
    const r = applyEvent(state, e);
    if ("reload" in r) throw new Error("reload: " + r.reload);
    state = r.state;
  }
  return state;
}

describe("applyEvent", () => {
  it("keeps a file in preparation with its live answer and clears it on finish", () => {
    const baseState = fromSnapshot({ ...base, messages: [msg("a", "assistant")] });
    const pending = run(baseState, [ev("turn.activity", { message_id: "a", preparing_file: true }, 3)]);
    expect(pending.preparingFile).toBe("a");
    expect(pending.messages.a!.parts).toEqual([]);
    expect(run(pending, [ev("turn.activity", { message_id: "a", preparing_file: false }, 4)]).preparingFile).toBeUndefined();
    expect(run(pending, [ev("turn.finished", { message_id: "a", status: "stopped" }, 4)]).preparingFile).toBeUndefined();
    expect(run(baseState, [ev("turn.activity", { message_id: "missing", preparing_file: true }, 3)]).preparingFile).toBeUndefined();
  });
  it("remembers when a queued answer started, so its live timer counts from there", () => {
    seq = 2;
    const s = run(fromSnapshot(base), [
      ev("message.created", msg("q", "assistant", { status: "queued", created_at: 1 })),
      { ...ev("turn.started", { message_id: "q" }), at: 9000 } as ChatEvent,
    ]);
    expect(s.messages["q"]!.status).toBe("running");
    expect(s.started["q"]).toBe(9000);
  });

  it("builds an answer from part.added and deltas, in order", () => {
    seq = 2;
    const s = run(fromSnapshot(base), [
      ev("message.created", msg("u", "user", { parts: [{ type: "text", text: "hi" }] })),
      ev("message.created", msg("a", "assistant", { parent_id: "u" })),
      ev("turn.started", { message_id: "a", model: "qwen3.8:27b" }),
      ev("part.added", { message_id: "a", index: 0, part: { type: "thinking", text: "Let" } }),
      ev("thinking.delta", { message_id: "a", index: 0, text: " me" }),
      ev("part.updated", { message_id: "a", index: 0, part: { type: "thinking", text: "Let me", duration_ms: 900 } }),
      ev("part.added", { message_id: "a", index: 1, part: { type: "text", text: "Hel" } }),
      ev("text.delta", { message_id: "a", index: 1, text: "lo" }),
      ev("turn.finished", { message_id: "a", status: "complete", usage: { completion_tokens: 3 } }),
    ]);
    const a = s.messages["a"]!;
    expect(a.parts).toEqual([
      { type: "thinking", text: "Let me", duration_ms: 900 },
      { type: "text", text: "Hello" },
    ]);
    expect(a.status).toBe("complete");
    expect(a.usage?.completion_tokens).toBe(3);
    expect(s.seq).toBe(seq);
  });

  it("keeps earlier objects untouched (no mutation of the previous state)", () => {
    seq = 2;
    const s1 = run(fromSnapshot(base), [ev("message.created", msg("a", "assistant", { parts: [{ type: "text", text: "a" }] }))]);
    const before = JSON.stringify(s1);
    run(s1, [ev("text.delta", { message_id: "a", index: 0, text: "b" })]);
    expect(JSON.stringify(s1)).toBe(before);
  });

  it("ignores a duplicate or older seq (replay overlap after reconnect)", () => {
    seq = 2;
    const s = run(fromSnapshot(base), [ev("message.created", msg("a", "assistant", { parts: [{ type: "text", text: "a" }] }))]);
    const dup = applyEvent(s, ev("text.delta", { message_id: "a", index: 0, text: "x" }, 3));
    expect("state" in dup && dup.state).toBe(s);
  });

  it("asks for a reload when seq jumps (missed events)", () => {
    const r = applyEvent(fromSnapshot(base), ev("text.delta", { message_id: "a", index: 0, text: "x" }, 4));
    expect(r).toEqual({ reload: "gap" });
  });

  it("asks for a reload on snapshot_required", () => {
    const r = applyEvent(fromSnapshot(base), ev("snapshot_required", { reason: "pruned" }, 3));
    expect(r).toEqual({ reload: "pruned" });
  });

  it("asks for a reload when a delta names a part it does not have", () => {
    seq = 2;
    const s = run(fromSnapshot(base), [ev("message.created", msg("a", "assistant"))]);
    expect(applyEvent(s, ev("text.delta", { message_id: "a", index: 0, text: "x" }))).toEqual({ reload: "missing_part" });
  });

  it("ignores hello and unknown event types, still advancing seq for numbered ones", () => {
    const s0 = fromSnapshot(base);
    const h = applyEvent(s0, { type: "hello", at: 1, data: { protocol: "1.0.2", seq: 2 } } as ChatEvent);
    expect("state" in h && h.state).toBe(s0);
    const u = applyEvent(s0, { seq: 3, type: "future.thing", at: 1, data: {} } as unknown as ChatEvent);
    expect("state" in u && u.state.seq).toBe(3);
  });

  it("tracks jobs: steps upserted by seq, changes by path, progress, correction", () => {
    seq = 2;
    const job = { id: "j", conversation_id: CONV, message_id: "a", project: "p", project_dir: "/p", status: "running", started_at: 1, steps: [], changes: [] };
    const s = run(fromSnapshot(base), [
      ev("job.started", job),
      ev("job.step", { job_id: "j", step: { seq: 1, at: 1, kind: "command", title: "pytest", status: "running" } }),
      ev("job.step", { job_id: "j", step: { seq: 1, at: 2, kind: "command", title: "pytest", status: "ok", exit_code: 0 } }),
      ev("job.file_changed", { job_id: "j", change: { path: "a.py", change: "added", diff_truncated: false } }),
      ev("job.file_changed", { job_id: "j", change: { path: "a.py", change: "modified", diff: "+x", diff_truncated: false } }),
      ev("job.progress", { job_id: "j", progress: { phase: "check", round: 2 } }),
      ev("job.correction_received", { job_id: "j", message_id: "u2" }),
    ]);
    const j = s.jobs["j"]!;
    expect(j.steps).toEqual([{ seq: 1, at: 2, kind: "command", title: "pytest", status: "ok", exit_code: 0 }]);
    expect(j.changes).toEqual([{ path: "a.py", change: "modified", diff: "+x", diff_truncated: false }]);
    expect(j.progress?.round).toBe(2);
    expect(s.corrections["u2"]).toBe("j");
  });

  it("keeps interim replies separate from job steps and final text through replay and reload", () => {
    const job = { id: "j", conversation_id: CONV, message_id: "a", project: "p", project_dir: "/p", status: "running" as const, started_at: 1, steps: [], changes: [] };
    const first = { at: 2, after_message_id: "a", text: "The parser works." };
    const reply = { at: 4, after_message_id: "u2", text: "I am checking the export." };
    const snapshot = { ...base, jobs: [job], messages: [msg("a", "assistant"), msg("u2", "user", { parent_id: "a" })] };
    // The correction event can predate our snapshot. The reply must still find its question.
    const earlier = fromSnapshot(snapshot);
    const event = ev("job.update", { job_id: "j", update: reply }, 4);
    const live = run(earlier, [ev("job.update", { job_id: "j", update: first }, 3), event, event]);
    expect(live.jobs.j).toEqual({ ...job, updates: [first, reply] });
    expect(live.corrections).toEqual({ u2: "j" });
    expect(live.messages).toBe(earlier.messages);
    expect(earlier.jobs.j).toEqual(job);
    const delivered = { ...job, status: "delivered" as const, updates: [first, reply] };
    const finished = run(live, [ev("job.finished", delivered, 5)]);
    const restored = fromSnapshot({ ...snapshot, jobs: [delivered], seq: 5 });
    expect(restored.corrections).toEqual({ u2: "j" });
    expect(restored.jobs).toEqual(finished.jobs);
    expect(applyEvent(fromSnapshot(base), ev("job.update", { job_id: "j", update: reply }, 3))).toEqual({ reload: "missing_job" });
  });

  it("marks jobs undone and redone as the host says (1.56.0, C1)", () => {
    seq = 2;
    const job = { id: "j", conversation_id: CONV, message_id: "a", project: "p", project_dir: "/p", status: "delivered", started_at: 1, steps: [], changes: [] };
    let s = run(fromSnapshot(base), [ev("job.finished", job), ev("job.finished", { ...job, id: "k" })]);
    s = run(s, [ev("job.undone", { project_id: "chat/p", job_ids: ["k", "j", "gone"] })]);
    expect([s.jobs["j"]!.undone, s.jobs["k"]!.undone]).toEqual([true, true]);
    expect(s.jobs["gone"]).toBeUndefined();
    s = run(s, [ev("job.redone", { project_id: "chat/p", job_id: "j" })]);
    expect([s.jobs["j"]!.undone, s.jobs["k"]!.undone]).toEqual([undefined, true]);
  });

  it("tracks approvals from requested to resolved", () => {
    seq = 2;
    const ap = { id: "p", conversation_id: CONV, kind: "command", status: "pending", created_at: 1, expires_at: 9, command: "ls" };
    const s = run(fromSnapshot(base), [
      ev("approval.requested", ap),
      ev("approval.resolved", { ...ap, status: "answered", answer: { allow: true, answered_at: 2 } }),
    ]);
    expect(s.approvals["p"]?.status).toBe("answered");
  });

  it("replays the recorded live run (session 2, run 1) without a reload", () => {
    const url = join(__dirname, "../../../docs/0.5.0/evidence/chat-live-2026-12-04/run1-events-no-deltas.jsonl");
    const lines = readFileSync(url, "utf8").trim().split("\n").map((l) => JSON.parse(l) as ChatEvent);
    // The fixture had its delta events removed: renumber so the gap check does not fire.
    let n = 0;
    const events = lines.filter((e) => e.type !== "hello").map((e) => ({ ...e, seq: ++n }));
    let s = fromSnapshot({ ...base, conversation: { ...base.conversation, id: lines[0]!.conversation_id! }, seq: 0 });
    for (const e of events) {
      const r = applyEvent(s, e as ChatEvent);
      // Text parts only grow by deltas, which this fixture lacks: a missing part is the only reload allowed.
      if ("reload" in r) throw new Error(`${r.reload} at ${e.type}`);
      s = r.state;
    }
    expect(Object.keys(s.jobs)).toHaveLength(2);
    expect(Object.values(s.jobs).map((j) => j.status).sort()).toEqual(["delivered", "stopped"]);
    expect(Object.values(s.approvals).every((a) => a.status === "answered")).toBe(true);
  });
});

describe("applyEvents (one render for every event that arrived in a frame)", () => {
  it("gives the same state as applying the events one by one", () => {
    seq = 2;
    const start = fromSnapshot(base);
    const events = [
      ev("message.created", msg("a", "assistant")),
      ev("part.added", { message_id: "a", index: 0, part: { type: "text", text: "1" } }),
      ...Array.from({ length: 50 }, (_, i) => ev("text.delta", { message_id: "a", index: 0, text: ` ${i + 2}` })),
    ];
    const r = applyEvents(start, events);
    expect("state" in r && r.state).toEqual(run(start, events));
  });

  it("stops at the first event that needs a reload and says why", () => {
    seq = 2;
    const r = applyEvents(fromSnapshot(base), [ev("message.created", msg("a", "assistant")), ev("snapshot_required", { reason: "x" }), ev("message.created", msg("b", "assistant"))]);
    expect(r).toEqual({ reload: "x" });
  });

  it("gives back the same object when nothing changed", () => {
    const s = fromSnapshot(base);
    const r = applyEvents(s, [ev("hello", { seq: 2 }, 1)]);
    expect("state" in r && r.state).toBe(s);
  });
});
