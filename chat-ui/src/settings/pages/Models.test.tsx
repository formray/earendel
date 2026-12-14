import { renderHook } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import type { ModelList } from "@/contract";
import { useStore } from "@/state/store";
import { useListedModels } from "./Models";

describe("Settings › Models › the listed models", () => {
  it("before the engine lists any, read the same empty list each time (no uncached-snapshot warning)", () => {
    useStore.setState({ models: undefined });
    const { result, rerender } = renderHook(() => useListedModels());
    const first = result.current;
    rerender();
    expect(result.current).toEqual([]);
    expect(result.current).toBe(first);
  });

  it("are the chat API's list once it comes", () => {
    const listed = { default: "light", models: [{ id: "light" }] } as unknown as ModelList;
    useStore.setState({ models: listed } as never);
    const { result } = renderHook(() => useListedModels());
    expect(result.current).toBe(listed.models);
  });
});
