import { act, cleanup, renderHook, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { ApiError, type ChatApi } from "@/api/client";
import type { Conversation, Job } from "@/contract";
import { fromSnapshot } from "@/state/conversation";
import { useStore } from "@/state/store";
import { restored } from "../store";
import type { Review } from "../types";
import { useChanges } from "./useChanges";

const conversation: Conversation = { id: "c1", title: "T", created_at: 1, updated_at: 1, pinned: false, archived: false, personal_memory: true, params: {}, variables: {}, current_message_id: null, seq: 1 };
const job: Job = {
  id: "j1", conversation_id: "c1", message_id: "a1", project: "a-hello", project_dir: "/p/a-hello", status: "delivered", started_at: 1, steps: [],
  changes: [{ path: "index.html", kind: "modified" }],
} as unknown as Job;

/** The host answers the review route with `error`. */
function refusing(error: ApiError) {
  useStore.setState({
    api: { request: vi.fn(() => Promise.reject(error)) } as unknown as ChatApi,
    conv: fromSnapshot({ conversation, messages: [], jobs: [job], approvals: [], seq: 1 }),
  });
  return renderHook(() => useChanges(() => "Add a title")).result;
}

describe("Changes of the shown chat's last job (G2 1.21.0)", () => {
  afterEach(cleanup);

  it("shows the job's own changes when the host has no review route (404 not_found)", async () => {
    const result = refusing(new ApiError(404, "not_found", "no route"));
    await waitFor(() => expect(result.current.kind).toBe("rows"));
  });

  it("only requests changes in the assigned folder after a move", async () => {
    const request = vi.fn(() => Promise.resolve({ project_id: "chat/garden", files: [], job_id: null }));
    const garden = { ...job, id: "garden-job", project_dir: "/p/chat/garden", started_at: 0 };
    useStore.setState({
      api: { request } as unknown as ChatApi,
      conv: fromSnapshot({ conversation: { ...conversation, project: "chat/garden" }, messages: [], jobs: [job, garden], approvals: [], seq: 1 }),
    });
    const result = renderHook(() => useChanges(() => "Old request")).result;
    await waitFor(() => expect(result.current.kind).toBe("rows"));
    expect(request).toHaveBeenCalledWith("GET", "/jobs/garden-job/review");
    expect(request).not.toHaveBeenCalledWith("GET", "/jobs/j1/review");
    expect(result.current).toMatchObject({ request: "" });
  });

  it("says the job is gone when the host does not know it (404 job_not_found)", async () => {
    const result = refusing(new ApiError(404, "job_not_found", "no such job"));
    await waitFor(() => expect(result.current).toEqual({ kind: "message", text: "This job is no longer available in Earendel." }));
  });

  it("asks the host again after an undo or redo, which changes the folder but not the job", async () => {
    const review = { project_id: "chat/a-hello", job_id: "j1", request: "Add a title", files: [{ path: "index.html", status: "modified", diff: "", added: 1, removed: 1 }], history: [], redo: null } as unknown as Review;
    const request = vi.fn(() => Promise.resolve(review));
    useStore.setState({ api: { request } as unknown as ChatApi, conv: fromSnapshot({ conversation, messages: [], jobs: [job], approvals: [], seq: 1 }) });
    const result = renderHook(() => useChanges(() => "Add a title")).result;
    await waitFor(() => expect(result.current.kind).toBe("rows"));
    request.mockImplementation(() => Promise.resolve({ ...review, job_id: null, files: [] }));
    act(() => restored());
    await waitFor(() => expect(result.current).toMatchObject({ kind: "rows", rows: [] }));
    expect(request).toHaveBeenCalledTimes(2);
  });
});
