import { describe, expect, it, vi } from "vitest";
import type { ChatEvent, GitStatus } from "@/contract";

// The app stream, as the store hands it to its followers.
const followers = vi.hoisted(() => [] as ((e: ChatEvent) => void)[]);
vi.mock("@/state/store", async (real) => ({
  ...(await real<typeof import("@/state/store")>()),
  followAppEvents: (f: (e: ChatEvent) => void) => (followers.push(f), () => {}),
}));
vi.mock("./api", () => ({ git: { status: vi.fn(() => Promise.resolve({ repo: true, branch: "earendel/recipes" } as GitStatus)) } }));
const { git } = await import("./api");
const { refreshStatus } = await import("./store");

const tell = (e: Pick<ChatEvent, "type" | "data">) => followers.forEach((f) => f({ ...e, seq: 7, conversation_id: "c1", at: 1 } as ChatEvent));

describe("an undo or redo told by the host (job.undone, job.redone)", () => {
  it("reads again every folder status shown, so the branch row stops counting the undone files", async () => {
    await refreshStatus("c:c1");
    await refreshStatus("recipes");
    vi.mocked(git.status).mockClear();
    tell({ type: "job.undone", data: { project_id: "p1", job_ids: ["j1"] } });
    tell({ type: "job.redone", data: { project_id: "p1", job_id: "j1" } });
    expect(git.status).toHaveBeenCalledTimes(4);
    expect(git.status).toHaveBeenCalledWith({ conversation: "c1" });
    expect(git.status).toHaveBeenCalledWith({ project: "recipes" });
  });

  it("the stream's other events read nothing", () => {
    vi.mocked(git.status).mockClear();
    tell({ type: "approval.resolved", data: { id: "a1" } } as Pick<ChatEvent, "type" | "data">);
    expect(git.status).not.toHaveBeenCalled();
  });
});
