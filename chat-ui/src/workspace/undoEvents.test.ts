import { describe, expect, it, vi } from "vitest";
import type { ChatEvent } from "@/contract";

// The app stream, as the store hands it to its followers.
const followers = vi.hoisted(() => [] as ((e: ChatEvent) => void)[]);
vi.mock("@/state/store", async (real) => ({
  ...(await real<typeof import("@/state/store")>()),
  followAppEvents: (f: (e: ChatEvent) => void) => (followers.push(f), () => {}),
}));
const { useWorkspace } = await import("./store");

const tell = (e: Pick<ChatEvent, "type" | "data">) => followers.forEach((f) => f({ ...e, seq: 7, conversation_id: "c1", at: 1 } as ChatEvent));

describe("an undo or redo told by the host (job.undone, job.redone, 1.47.0)", () => {
  it("from any client, Changes and Files read again", () => {
    const before = useWorkspace.getState().restores;
    tell({ type: "job.undone", data: { project_id: "p1", job_ids: ["j2", "j1"] } });
    tell({ type: "job.redone", data: { project_id: "p1", job_id: "j2" } });
    expect(useWorkspace.getState().restores).toBe(before + 2);
  });

  it("the stream's other events leave them as they are", () => {
    const before = useWorkspace.getState().restores;
    tell({ type: "approval.resolved", data: { id: "a1" } } as Pick<ChatEvent, "type" | "data">);
    expect(useWorkspace.getState().restores).toBe(before);
  });
});
