import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { Tooltip } from "radix-ui";
import { afterEach, expect, it, vi } from "vitest";
import { useStore } from "@/state/store";
import { levels, parseDownloads } from "./downloads";
import { LevelCards } from "./LevelCards";
import { parseMachine } from "./machine";

const previous = useStore.getState().models;
afterEach(() => {
  cleanup();
  useStore.setState({ models: previous });
});

function show(models: object[], active?: string, roles: object[] = []) {
  const onActive = vi.fn();
  const actions = { reset: vi.fn(), configure: vi.fn() };
  const rows = levels(parseDownloads({ downloads: { models } }, "en"), "en");
  render(
    <LevelCards levels={rows} models={[]} selected={{}} machine={parseMachine({ roles })} active={active} onActive={onActive} actions={actions} />,
    { wrapper: Tooltip.Provider },
  );
  return { onActive, ...actions };
}

it("keeps the three purposes and the current models visible, with technical details available on focus", async () => {
  const model = { name: "Gemma 4 E4B", slot: "light", id: "local", quant: "Q8_0", available: true, reasoning: [], vision: true, cloud: false };
  useStore.setState({ models: { models: [model], default: model.id } });
  const { onActive } = show([
    { name: model.name, role: model.slot, state: "loaded", path: "/external/Gemma.gguf", disk: "external" },
    { name: "Inkling 2 Mini", role: "medium", state: "downloaded" },
    { name: "Qwen4 35B-A3B", role: "heavy", state: "downloaded" },
  ], "Medium");
  const rows = screen.getAllByRole("button");
  expect(rows).toHaveLength(3);
  const light = screen.getByRole("button", { name: /Arc Light, Gemma 4 E4B/ });
  expect(light.textContent).toContain("Quick replies");
  expect(light.textContent).not.toContain("Q8");
  expect(screen.getByText("Text and documents")).toBeTruthy();
  expect(screen.getByText("Complex projects")).toBeTruthy();
  fireEvent.focus(light);
  const tip = await screen.findByRole("tooltip");
  for (const fact of ["Q8", "in memory", "default", "sees pictures", "external disk", "/external/Gemma.gguf"]) {
    expect(tip.textContent).toContain(fact);
  }
  fireEvent.click(light);
  fireEvent.click(screen.getByRole("button", { name: /Arc Medium, Inkling 2 Mini/, pressed: true }));
  expect(onActive.mock.calls).toEqual([["Light"], [undefined]]);
});

it("shows progress and problems without hovering and keeps recovery actions independent of the row", () => {
  const { onActive, configure, reset } = show([
    { name: "Small", role: "light", state: "failed" },
    { name: "Middle", role: "medium", state: "downloading", done_bytes: 45, total_bytes: 100 },
    { name: "Big", role: "heavy", state: "disconnected" },
  ], undefined, [{ role: "heavy", file: "/external/Big.gguf" }]);
  expect(screen.getByText("Download failed")).toBeTruthy();
  expect(screen.getByText("downloading… 45 %")).toBeTruthy();
  expect(screen.getByText("not available: disk not connected")).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "Download and set up" }));
  fireEvent.click(screen.getByRole("button", { name: "Back to Arc’s model" }));
  expect(configure).toHaveBeenCalledWith("light");
  expect(reset).toHaveBeenCalledWith("heavy");
  expect(onActive).not.toHaveBeenCalled();
});
