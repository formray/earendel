import { act, cleanup, renderHook, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { ChatApi } from "@/api/client";
import { useStore } from "@/state/store";
import { restored } from "../store";
import { useProjectTree } from "./useProjectTree";

describe("Files' list of the project folder", () => {
  afterEach(cleanup);

  it("is read again at once when an undo or redo put files back", async () => {
    const request = vi.fn((_m: string, path: string) =>
      Promise.resolve(path.endsWith("/project") ? { dir: "/p/hello", name: "hello", exists: true, busy: false } : { path: "", entries: [], truncated: false }),
    );
    useStore.setState({ api: { request } as unknown as ChatApi });
    const { result } = renderHook(() => useProjectTree("c1", []));
    await waitFor(() => expect(result.current.tree.status).toBe("ready"));
    const reads = request.mock.calls.length;
    act(() => restored());
    await waitFor(() => expect(request.mock.calls.length).toBeGreaterThan(reads));
  });
});
